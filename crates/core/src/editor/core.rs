use crate::model::*;
use super::json::{self, JsonFormat, JsonFormatError};
use super::perf_trail::{self, Changes, EditTrail, InlinePath, Kept, Places, StructuralHint};
use std::cell::{Cell, RefCell};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;
use unicode_segmentation::UnicodeSegmentation;

pub const TITLE: BlockId = BlockId(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub block: BlockId,
    pub offset: usize,
}

impl Pos {
    pub fn new(block: BlockId, offset: usize) -> Self {
        Pos { block, offset }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Self {
        Selection { anchor: p, head: p }
    }
    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Child(usize),
    Cell(usize, usize, usize),
}

pub type Path = Vec<Seg>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub id: BlockId,
    pub text: bool,
    pub scope: Option<BlockId>,
}

pub fn find_path(blocks: &[Block], id: BlockId) -> Option<Path> {
    for (i, b) in blocks.iter().enumerate() {
        if b.id == id {
            return Some(vec![Seg::Child(i)]);
        }
        if let Some(mut p) = find_path(&b.children, id) {
            p.insert(0, Seg::Child(i));
            return Some(p);
        }
        if let BlockKind::Table(t) = &b.kind {
            for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    if let Some(mut p) = find_path(&cell.blocks, id) {
                        let first = match p[0] {
                            Seg::Child(k) => Seg::Cell(r, c, k),
                            s => s,
                        };
                        p[0] = first;
                        p.insert(0, Seg::Child(i));
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

pub fn path_index(blocks: &[Block]) -> HashMap<BlockId, Path> {
    fn walk(blocks: &[Block], base: &[Seg], seg: &dyn Fn(usize) -> Seg, out: &mut HashMap<BlockId, Path>) {
        for (i, b) in blocks.iter().enumerate() {
            let mut p = Vec::with_capacity(base.len() + 1);
            p.extend_from_slice(base);
            p.push(seg(i));
            if !b.children.is_empty() {
                walk(&b.children, &p, &Seg::Child, out);
            }
            if let BlockKind::Table(t) = &b.kind {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        if !cell.blocks.is_empty() {
                            walk(&cell.blocks, &p, &move |k| Seg::Cell(r, c, k), out);
                        }
                    }
                }
            }
            out.entry(b.id).or_insert(p);
        }
    }
    let mut out = HashMap::with_capacity_and_hasher(blocks.len(), Default::default());
    walk(blocks, &[], &Seg::Child, &mut out);
    out
}

fn inside_of(paths: HashMap<BlockId, Path>, ids: &[BlockId]) -> impl Fn(BlockId) -> bool + use<> {
    let set: HashSet<Path> = ids.iter().filter_map(|id| paths.get(id)).cloned().collect();
    move |id| paths.get(&id).is_some_and(|p| (1..=p.len()).any(|n| set.contains(&p[..n])))
}

pub fn block_index(doc: &Document) -> HashMap<BlockId, &Block> {
    fn walk<'a>(blocks: &'a [Block], out: &mut HashMap<BlockId, &'a Block>) {
        for b in blocks {
            out.entry(b.id).or_insert(b);
            if !b.children.is_empty() {
                walk(&b.children, out);
            }
            if let BlockKind::Table(t) = &b.kind {
                t.rows.iter().flatten().for_each(|c| walk(&c.blocks, out));
            }
        }
    }
    let mut out = HashMap::with_capacity_and_hasher(doc.blocks.len(), Default::default());
    walk(&doc.blocks, &mut out);
    out
}

pub fn unit_positions(units: &[Unit]) -> HashMap<BlockId, usize> {
    units.iter().enumerate().map(|(i, u)| (u.id, i)).collect()
}

pub fn block_at<'a>(blocks: &'a [Block], path: &[Seg]) -> Option<&'a Block> {
    let Seg::Child(i) = path[0] else { return None };
    let mut b = blocks.get(i)?;
    for seg in &path[1..] {
        b = match *seg {
            Seg::Child(k) => b.children.get(k)?,
            Seg::Cell(r, c, k) => match &b.kind {
                BlockKind::Table(t) => t.rows.get(r)?.get(c)?.blocks.get(k)?,
                _ => return None,
            },
        };
    }
    Some(b)
}

pub fn block_at_mut<'a>(blocks: &'a mut [Block], path: &[Seg]) -> Option<&'a mut Block> {
    let Seg::Child(i) = path[0] else { return None };
    let mut b = blocks.get_mut(i)?;
    for seg in &path[1..] {
        b = match *seg {
            Seg::Child(k) => b.children.get_mut(k)?,
            Seg::Cell(r, c, k) => match &mut b.kind {
                BlockKind::Table(t) => t.rows.get_mut(r)?.get_mut(c)?.blocks.get_mut(k)?,
                _ => return None,
            },
        };
    }
    Some(b)
}

pub fn siblings_at<'a>(blocks: &'a [Block], path: &[Seg]) -> Option<(&'a [Block], usize)> {
    let (last, outer) = path.split_last()?;
    if outer.is_empty() {
        let Seg::Child(i) = *last else { return None };
        return Some((blocks, i));
    }
    let parent = block_at(blocks, outer)?;
    match (*last, &parent.kind) {
        (Seg::Child(k), _) => Some((&parent.children, k)),
        (Seg::Cell(r, c, k), BlockKind::Table(t)) => Some((&t.rows.get(r)?.get(c)?.blocks, k)),
        _ => None,
    }
}

pub fn container_mut<'a>(blocks: &'a mut Vec<Block>, path: &[Seg]) -> Option<(&'a mut Vec<Block>, usize)> {
    if path.len() == 1 {
        let Seg::Child(i) = path[0] else { return None };
        return Some((blocks, i));
    }
    let parent = block_at_mut(blocks, &path[..path.len() - 1])?;
    match *path.last().unwrap() {
        Seg::Child(k) => Some((&mut parent.children, k)),
        Seg::Cell(r, c, k) => match &mut parent.kind {
            BlockKind::Table(t) => Some((&mut t.rows.get_mut(r)?.get_mut(c)?.blocks, k)),
            _ => None,
        },
    }
}

pub fn parent_path(path: &[Seg]) -> Option<&[Seg]> {
    if path.len() > 1 { Some(&path[..path.len() - 1]) } else { None }
}

pub const MAX_NEST_DEPTH: usize = 16;

fn nest_depth(path: &[Seg]) -> usize {
    path.iter().rev().take_while(|s| matches!(s, Seg::Child(_))).count()
}

fn seg_index(s: Seg) -> usize {
    match s {
        Seg::Child(i) | Seg::Cell(_, _, i) => i,
    }
}

fn with_index(s: Seg, i: usize) -> Seg {
    match s {
        Seg::Child(_) => Seg::Child(i),
        Seg::Cell(r, c, _) => Seg::Cell(r, c, i),
    }
}

pub fn units(doc: &Document) -> Vec<Unit> {
    let mut out = Vec::with_capacity(doc.blocks.len() + 1);
    out.push(Unit { id: TITLE, text: true, scope: None });
    fn walk(blocks: &[Block], scope: Option<BlockId>, out: &mut Vec<Unit>) {
        let mut hide_below: Option<u8> = None;
        for b in blocks {
            if let Some(level) = hide_below {
                match b.kind {
                    BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                    _ => continue,
                }
            }
            if b.kind.has_text() {
                out.push(Unit { id: b.id, text: true, scope });
                if let BlockKind::Heading { level, .. } = b.kind
                    && b.folded
                {
                    hide_below = Some(level);
                }
                if !b.folded && !b.children.is_empty() {
                    walk(&b.children, scope, out);
                }
            } else if b.kind.is_container() {
                if !b.children.is_empty() {
                    walk(&b.children, scope, out);
                }
            } else if let BlockKind::Table(t) = &b.kind {
                for row in &t.rows {
                    for cell in row {
                        walk(&cell.blocks, Some(b.id), out);
                    }
                }
            } else {
                out.push(Unit { id: b.id, text: false, scope });
            }
        }
    }
    walk(&doc.blocks, None, &mut out);
    out
}

fn first_visible_block(blocks: &[Block]) -> Option<&Block> {
    for b in blocks {
        if b.kind.has_text() {
            return Some(b);
        } else if b.kind.is_container() {
            if let Some(found) = first_visible_block(&b.children) {
                return Some(found);
            }
        } else if let BlockKind::Table(t) = &b.kind {
            for row in &t.rows {
                for cell in row {
                    if let Some(found) = first_visible_block(&cell.blocks) {
                        return Some(found);
                    }
                }
            }
        } else {
            return Some(b);
        }
    }
    None
}

pub fn prev_grapheme(s: &str, offset: usize) -> usize {
    s[..offset].grapheme_indices(true).next_back().map(|(i, _)| i).unwrap_or(0)
}

pub fn next_grapheme(s: &str, offset: usize) -> usize {
    s[offset..].graphemes(true).next().map(|g| offset + g.len()).unwrap_or(s.len())
}

pub fn prev_word(s: &str, offset: usize) -> usize {
    let mut last = 0;
    for (i, w) in s.split_word_bound_indices() {
        if i >= offset {
            break;
        }
        if !w.trim().is_empty() {
            last = i;
        }
    }
    last
}

pub fn next_word(s: &str, offset: usize) -> usize {
    for (i, w) in s.split_word_bound_indices() {
        let end = i + w.len();
        if end > offset && !w.trim().is_empty() {
            return end;
        }
    }
    s.len()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropPlace {
    Before,
    After,
    FirstChild,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionPlace {
    Before,
    After,
    Inside,
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    static CJ_SEGMENTER: Option<icu_segmenter::WordSegmenter> =
        icu_segmenter::WordSegmenter::try_new_dictionary_unstable(&CjDictionary, Default::default()).ok();
}

pub fn word_at(s: &str, offset: usize) -> Range<usize> {
    let Some(r) = s.split_word_bound_indices().find(|(i, w)| offset >= *i && offset < i + w.len()).map(|(i, w)| i..i + w.len()) else { return offset..offset };
    #[cfg(not(target_arch = "wasm32"))]
    if s[r.clone()].chars().next().is_some_and(cjk) {
        let start = s[..r.start].char_indices().rev().take_while(|(_, c)| cjk(*c)).last().map_or(r.start, |(i, _)| i);
        let end = s[r.end..].char_indices().find(|(_, c)| !cjk(*c)).map_or(s.len(), |(i, _)| r.end + i);
        let at = offset - start;
        if let Some(found) = CJ_SEGMENTER.with(|seg| {
            let seg = seg.as_ref()?;
            let mut prev = 0;
            for b in seg.as_borrowed().segment_str(&s[start..end]) {
                if b > at { return Some(start + prev..start + b) }
                prev = b;
            }
            None
        }) {
            return found;
        }
    }
    r
}

#[cfg(not(target_arch = "wasm32"))]
struct CjDictionary;

#[cfg(not(target_arch = "wasm32"))]
mod cj_dictionary {
    use icu_provider::prelude::*;
    use icu_segmenter::provider::*;
    macro_rules! baked { ($($m:ty),*) => { $(impl DataProvider<$m> for super::CjDictionary {
        fn load(&self, req: DataRequest) -> Result<DataResponse<$m>, DataError> { Baked.load(req) }
    })* } }
    baked!(SegmenterBreakWordV1, SegmenterBreakWordOverrideV1, SegmenterDictionaryAutoV2, SegmenterBreakGraphemeClusterV1);
    impl DataProvider<SegmenterDictionaryExtendedV2> for super::CjDictionary {
        fn load(&self, req: DataRequest) -> Result<DataResponse<SegmenterDictionaryExtendedV2>, DataError> {
            Err(DataErrorKind::IdentifierNotFound.with_req(SegmenterDictionaryExtendedV2::INFO, req))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF66}'..='\u{FF9F}' | '\u{20000}'..='\u{3134F}')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintedBlockKind {
    Text,
    Heading(u8),
    Bullet,
    Ordered,
    Todo,
}

impl PaintedBlockKind {
    pub fn from_block_kind(kind: &BlockKind) -> Option<Self> {
        match kind {
            BlockKind::Text => Some(Self::Text),
            BlockKind::Heading { level, .. } => Some(Self::Heading(*level)),
            BlockKind::Bullet => Some(Self::Bullet),
            BlockKind::Ordered { .. } => Some(Self::Ordered),
            BlockKind::Todo { .. } => Some(Self::Todo),
            _ => None,
        }
    }

    pub fn to_block_kind(self) -> BlockKind {
        match self {
            Self::Text => BlockKind::Text,
            Self::Heading(level) => BlockKind::Heading { level: level.clamp(1, 9), seq_auto: false },
            Self::Bullet => BlockKind::Bullet,
            Self::Ordered => BlockKind::Ordered { seq: None },
            Self::Todo => BlockKind::Todo { done: false },
        }
    }

    pub fn matches_block_kind(self, kind: &BlockKind) -> bool {
        match (self, kind) {
            (Self::Text, BlockKind::Text) => true,
            (Self::Heading(a), BlockKind::Heading { level: b, .. }) => a == *b,
            (Self::Bullet, BlockKind::Bullet) => true,
            (Self::Ordered, BlockKind::Ordered { .. }) => true,
            (Self::Todo, BlockKind::Todo { .. }) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopiedFormat {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub text_color: Option<ColorName>,
    pub bg_color: Option<ColorName>,
    pub block_kind: Option<PaintedBlockKind>,
}

impl CopiedFormat {
    pub fn from_marks(marks: &Marks, block_kind: Option<PaintedBlockKind>) -> Self {
        Self {
            bold: marks.bold,
            italic: marks.italic,
            underline: marks.underline,
            strike: marks.strike,
            text_color: marks.text_color.clone(),
            bg_color: marks.bg_color.clone(),
            block_kind,
        }
    }

    fn matches_marks(&self, m: &Marks) -> bool {
        m.bold == self.bold
            && m.italic == self.italic
            && m.underline == self.underline
            && m.strike == self.strike
            && m.text_color == self.text_color
            && m.bg_color == self.bg_color
    }

    fn apply_to_marks(&self, m: &mut Marks) {
        m.bold = self.bold;
        m.italic = self.italic;
        m.underline = self.underline;
        m.strike = self.strike;
        m.text_color = self.text_color.clone();
        m.bg_color = self.bg_color.clone();
    }
}

#[derive(Clone)]
struct Snapshot {
    doc: Document,
    sel: Selection,
    extra_sels: Vec<Selection>,
    bytes: usize,
}

const UNDO_STEPS: usize = 500;
const UNDO_BYTES: usize = 256 << 20;
const UNDO_MIN_STEPS: usize = 20;

fn blocks_bytes(blocks: &[Block]) -> usize {
    fn walk(b: &Block, n: &mut usize) {
        *n += std::mem::size_of::<Block>()
            + b.text.text.len()
            + b.text.runs.len() * std::mem::size_of::<crate::model::Run>();
        if let BlockKind::Raw { xml, .. } = &b.kind {
            *n += xml.len();
        }
        if let BlockKind::Board(bd) = &b.kind {
            *n += bd.elements.len() * std::mem::size_of::<crate::board::types::Element>();
        }
        for c in &b.children {
            walk(c, n);
        }
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                for cb in &cell.blocks {
                    walk(cb, n);
                }
            }
        }
    }
    let mut n = 0;
    for b in blocks {
        walk(b, &mut n);
    }
    n
}

fn doc_bytes(doc: &Document) -> usize {
    doc.title.text.len() + blocks_bytes(&doc.blocks)
}

impl Snapshot {
    fn new(doc: Document, sel: Selection, extra_sels: Vec<Selection>) -> Self {
        let bytes = doc_bytes(&doc);
        Snapshot { doc, sel, extra_sels, bytes }
    }
}

#[derive(Clone)]
enum HistoryEntry {
    Full(std::sync::Arc<Snapshot>),
    BlockText { id: BlockId, text: RichText, sel: Selection, bytes: usize },
    Blocks { blocks: Vec<(BlockId, RichText)>, sel: Selection, extra_sels: Vec<Selection>, bytes: usize },
}

fn rich_text_bytes(t: &RichText) -> usize {
    t.text.len() + t.runs.len() * std::mem::size_of::<Run>()
}

fn blocks_text_bytes(blocks: &[(BlockId, RichText)], extra_sels: &[Selection]) -> usize {
    blocks.iter().map(|(_, t)| std::mem::size_of::<BlockId>() + rich_text_bytes(t)).sum::<usize>()
        + std::mem::size_of_val(extra_sels)
}

impl HistoryEntry {
    fn bytes(&self) -> usize {
        match self {
            HistoryEntry::Full(s) => s.bytes,
            HistoryEntry::BlockText { bytes, .. } => *bytes,
            HistoryEntry::Blocks { bytes, .. } => *bytes,
        }
    }

    #[cfg(test)]
    fn sel(&self) -> Selection {
        match self {
            HistoryEntry::Full(s) => s.sel,
            HistoryEntry::BlockText { sel, .. } => *sel,
            HistoryEntry::Blocks { sel, .. } => *sel,
        }
    }
}

#[derive(Clone, Debug)]
struct Composition {
    block: BlockId,
    prev_text: RichText,
    prev_sel: Selection,
    prev_extra_sels: Vec<Selection>,
    orig_range: Range<usize>,
    range: Range<usize>,
}

#[derive(Clone, Copy, Default)]
struct TextFlags {
    heading: bool,
    has_eq: bool,
    has_comment: bool,
}

pub const EQUATION: &str = "\u{fffc}";

pub const PARA_INDENT: &str = "\u{3000}\u{3000}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Delete,
    Equation,
    Other,
}

fn keep_outside_history(now: &Document, restored: &mut Document) {
    restored.icon = now.icon.clone();
    restored.comments = now.comments.clone();
    let mut folded = HashMap::default();
    now.for_each_block(|b| {
        folded.insert(b.id, b.folded);
    });
    fn walk(blocks: &mut [Block], folded: &HashMap<BlockId, bool>) {
        for b in blocks {
            if let Some(f) = folded.get(&b.id) {
                b.folded = *f;
            }
            walk(&mut b.children, folded);
            if let BlockKind::Table(t) = &mut b.kind {
                t.rows.iter_mut().flatten().for_each(|cell| walk(&mut cell.blocks, folded));
            }
        }
    }
    walk(&mut restored.blocks, &folded);
}

#[derive(Clone, Debug)]
pub struct RemovedComment {
    pub thread: crate::comments::Thread,
    at: usize,
    anchors: Vec<(BlockId, Option<Range<usize>>, String)>,
    history: Vec<Vec<(BlockId, Option<Range<usize>>, String)>>,
    depth: (usize, usize),
}

fn comment_anchors(doc: &Document, id: &str) -> Vec<(BlockId, Option<Range<usize>>, String)> {
    let mut words: HashMap<BlockId, String> = HashMap::default();
    doc.for_each_block(|b| { words.insert(b.id, b.text.text.clone()); });
    crate::comments::spans(doc).into_iter().filter(|s| s.id == id).map(|s| {
        let w = s.range.as_ref().and_then(|r| words.get(&s.block).and_then(|t| t.get(r.clone()))).unwrap_or_default().to_string();
        (s.block, s.range, w)
    }).collect()
}

fn comment_text_anchors(block: BlockId, text: &RichText, id: &str) -> Vec<(BlockId, Option<Range<usize>>, String)> {
    let mut out = vec![];
    let mut open: Option<Range<usize>> = None;
    for (r, m) in text.spans() {
        if m.comments.iter().any(|c| c == id) {
            match &mut open {
                Some(cur) => cur.end = r.end,
                None => open = Some(r),
            }
        } else if let Some(cur) = open.take() {
            let w = text.text.get(cur.clone()).unwrap_or_default().to_string();
            out.push((block, Some(cur), w));
        }
    }
    if let Some(cur) = open {
        let w = text.text.get(cur.clone()).unwrap_or_default().to_string();
        out.push((block, Some(cur), w));
    }
    out
}

fn strip_comment_text(text: &mut RichText, id: &str) {
    if text.runs.iter().any(|r| r.marks.comments.iter().any(|x| x == id)) {
        let n = text.len();
        text.update_marks(0..n, |m| m.comments.retain(|x| x != id));
    }
}

fn mark_comment_text(text: &mut RichText, id: &str, r: &Range<usize>, words: &str) {
    if words.is_empty() { return }
    let at = if text.text.get(r.clone()) == Some(words) {
        Some(r.start)
    } else {
        text.text.match_indices(words).map(|(i, _)| i).min_by_key(|i| i.abs_diff(r.start))
    };
    if let Some(at) = at {
        text.update_marks(at..at + words.len(), |m| crate::comments::add_id(&mut m.comments, id));
    }
}

fn map_text_links(text: &mut RichText, to: &dyn Fn(&str) -> Option<String>) {
    if text.runs.iter().any(|r| r.marks.link.as_deref().is_some_and(|l| to(l).is_some())) {
        let mut out = RichText::default();
        for (r, m) in text.spans() {
            let mut m = m.clone();
            if let Some(new) = m.link.as_deref().and_then(to) { m.link = Some(new); }
            out.push(&text.text[r], m);
        }
        *text = out;
    }
}

fn mark_comment(doc: &mut Document, id: &str, anchors: &[(BlockId, Option<Range<usize>>, String)]) {
    doc.for_each_block_mut(|b| {
        for (bid, r, words) in anchors {
            if *bid != b.id { continue }
            match r {
                None => if crate::comments::whole_block(&b.kind) { crate::comments::add_id(&mut b.comments, id) },
                Some(r) => if crate::comments::marks_text(&b.kind) { mark_comment_text(&mut b.text, id, r, words) },
            }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSel {
    pub anchor: BlockId,
    pub head: BlockId,
}

#[derive(Clone, Debug, PartialEq)]
enum Stop {
    Cell(BlockId, usize, usize),
    Block(BlockId),
    Root,
}

fn covers(outer: &[Seg], inner: &[Seg]) -> bool {
    outer.len() <= inner.len() && inner.starts_with(outer)
}

struct CachedUnits {
    struct_gen: u64,
    blocks_len: usize,
    units: Vec<Unit>,
    positions: Option<HashMap<BlockId, usize>>,
}

#[derive(Default)]
struct UnitsCache(RefCell<Option<CachedUnits>>);

impl Clone for UnitsCache {
    fn clone(&self) -> Self {
        UnitsCache(RefCell::new(None))
    }
}

#[derive(Clone)]
pub struct Core {
    pub doc: Document,
    pub sel: Selection,
    pub extra_sels: Vec<Selection>,
    pub block_sel: Option<BlockSel>,
    pub cell_sel: Option<super::table_ops::CellSel>,
    pub pending_marks: Option<Marks>,
    undo: std::collections::VecDeque<HistoryEntry>,
    undo_bytes: usize,
    redo: Vec<HistoryEntry>,
    last_edit: Option<(EditKind, Instant, BlockId)>,
    pub dirty: bool,
    pub generation: u64,
    pub display_gen: u64,
    pub struct_gen: u64,
    pub eq_gen: u64,
    pub toc_gen: u64,
    pub comment_gen: u64,
    dirty_text_base: u64,
    dirty_text_log: Vec<(u64, BlockId)>,
    trail: EditTrail,
    last_kept: Option<(u64, Arc<Kept>)>,
    last_hint: Option<StructuralHint>,
    composition: Option<Composition>,
    places: RefCell<Places>,
    units_cache: UnitsCache,
    loaded_tail_ids: HashSet<BlockId>,
    path_hits: Cell<u32>,
    reminders: RefCell<Option<(u64, Vec<InlineReminder>)>>,
    path_misses: Cell<(u32, u32)>,
    pub notice: Option<&'static str>,
    pub backspace_to_title: bool,
    pub markdown: bool,
    pub typing: Typing,
    typed_in_equation: Option<Pos>,
    last_explicit_code: Option<(BlockId, String)>,
    group: EditGroup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typing {
    pub md_shortcuts: bool,
    pub auto_pair: bool,
    pub smart_punct: bool,
    pub calc: bool,
    pub code_indent: u8,
}

impl Default for Typing {
    fn default() -> Self { Typing { md_shortcuts: true, auto_pair: false, smart_punct: false, calc: false, code_indent: 4 } }
}

impl Typing {
    pub fn indent(&self) -> &'static str {
        match self.code_indent { 0 => "\t", 2 => "  ", _ => "    " }
    }
}

const PAIRS: [(char, char); 13] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`'), ('（', '）'), ('“', '”'), ('‘', '’'), ('「', '」'), ('『', '』'), ('《', '》'), ('【', '】')];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupState {
    Empty,
    Blocks,
    Full,
}

#[derive(Debug, Default)]
struct EditGroup(Option<GroupState>);

impl Clone for EditGroup {
    fn clone(&self) -> Self { EditGroup(None) }
}

impl Core {
    pub fn new(doc: Document) -> Self {
        let start = match first_visible_block(&doc.blocks) {
            Some(b) if !doc.title.is_empty() && !(b.folded && matches!(b.kind, BlockKind::Code { .. })) => b.id,
            _ => TITLE,
        };
        Core {
            doc,
            sel: Selection::caret(Pos::new(start, 0)),
            extra_sels: vec![],
            block_sel: None,
            cell_sel: None,
            pending_marks: None,
            undo: Default::default(),
            undo_bytes: 0,
            redo: vec![],
            last_edit: None,
            dirty: false,
            generation: 0,
            display_gen: 0,
            struct_gen: 0,
            eq_gen: 0,
            toc_gen: 0,
            comment_gen: 0,
            dirty_text_base: 0,
            dirty_text_log: vec![],
            trail: EditTrail::default(),
            last_kept: None,
            last_hint: None,
            composition: None,
            places: Default::default(),
            units_cache: UnitsCache::default(),
            loaded_tail_ids: HashSet::default(),
            path_hits: Cell::new(u32::MAX),
            reminders: RefCell::new(None),
            path_misses: Cell::new((0, 1)),
            notice: None,
            backspace_to_title: false,
            markdown: false,
            typing: Typing::default(),
            typed_in_equation: None,
            last_explicit_code: None,
            group: EditGroup(None),
        }
    }

    pub fn take_explicit_code_fence(&mut self) -> Option<(BlockId, String)> {
        self.last_explicit_code.take()
    }

    pub fn reminders(&self) -> Vec<InlineReminder> {
        let mut memo = self.reminders.borrow_mut();
        if let Some((g, rs)) = memo.as_ref() && *g == self.generation { return rs.clone() }
        let rs = self.doc.reminders();
        *memo = Some((self.generation, rs.clone()));
        rs
    }

    fn inline_path(&self, id: BlockId) -> Option<InlinePath> {
        if let Some(p) = self.places.borrow().find_inline(&self.doc.blocks, id) {
            self.path_hits.set(self.path_hits.get().saturating_add(1));
            return Some(p);
        }
        let (misses, need) = self.path_misses.get();
        if misses + 1 < need {
            self.path_misses.set((misses + 1, need));
            return find_path(&self.doc.blocks, id).map(InlinePath::Heap);
        }
        let need = if self.path_hits.get() < 64 { (need * 2).min(1 << 16) } else { 1 };
        self.path_misses.set((0, need));
        self.places.borrow_mut().fill(&self.doc.blocks);
        self.path_hits.set(0);
        self.places.borrow().find_inline(&self.doc.blocks, id)
    }

    fn with_path<R>(&self, id: BlockId, f: impl FnOnce(&[Seg]) -> R) -> Option<R> {
        let p = self.inline_path(id)?;
        Some(f(p.as_slice()))
    }

    pub fn text_of(&self, id: BlockId) -> Option<&RichText> {
        if id == TITLE {
            return Some(&self.doc.title);
        }
        self.block(id).filter(|b| b.kind.has_text()).map(|b| &b.text)
    }

    pub fn path(&self, id: BlockId) -> Option<Path> {
        self.inline_path(id).map(InlinePath::into_vec)
    }

    pub fn text_mut(&mut self, id: BlockId) -> Option<&mut RichText> {
        if id == TITLE {
            return Some(&mut self.doc.title);
        }
        let p = self.inline_path(id)?;
        block_at_mut(&mut self.doc.blocks, p.as_slice()).filter(|b| b.kind.has_text()).map(|b| &mut b.text)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.with_path(id, |p| block_at(&self.doc.blocks, p)).flatten()
    }

    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.bump_structural();
        let p = self.inline_path(id)?;
        block_at_mut(&mut self.doc.blocks, p.as_slice())
    }

    #[inline]
    fn invalidate_units(&mut self) {
        *self.units_cache.0.get_mut() = None;
    }

    fn bump_structural(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.display_gen = self.display_gen.wrapping_add(1);
        self.struct_gen = self.struct_gen.wrapping_add(1);
        self.eq_gen = self.eq_gen.wrapping_add(1);
        self.toc_gen = self.toc_gen.wrapping_add(1);
        self.comment_gen = self.comment_gen.wrapping_add(1);
        self.dirty_text_log.clear();
        self.dirty_text_base = self.display_gen;
        self.last_hint = None;
        self.invalidate_units();
    }

    pub fn adopt_generations_after(&mut self, prev: &Core) {
        self.generation = prev.generation.max(self.generation).wrapping_add(1);
        self.display_gen = prev.display_gen.max(self.display_gen).wrapping_add(1);
        self.struct_gen = prev.struct_gen.max(self.struct_gen).wrapping_add(1);
        self.eq_gen = prev.eq_gen.max(self.eq_gen).wrapping_add(1);
        self.toc_gen = prev.toc_gen.max(self.toc_gen).wrapping_add(1);
        self.comment_gen = prev.comment_gen.max(self.comment_gen).wrapping_add(1);
        self.dirty_text_log.clear();
        self.dirty_text_base = self.display_gen;
        self.trail.clear();
        self.last_kept = None;
        self.last_hint = None;
        self.invalidate_units();
    }

    fn refresh_kept(&mut self) {
        if self.composition.is_some() {
            return;
        }
        if self.last_kept.as_ref().is_some_and(|(g, _)| *g == self.generation) {
            return;
        }
        let next = match self.last_kept.as_ref() {
            Some((g, prev)) => {
                let same = self.trail.covered_between(*g, self.generation).map(|ids| {
                    let h = StructuralHint::capture(&self.doc.blocks, ids, None, |id| self.path(id), *g);
                    perf_trail::same_blocks(&self.doc.blocks, &prev.blocks, Some((&h.touched_tops, h.before, h.after)))
                });
                Kept::of(&self.doc, Some(prev.as_ref()), same.as_ref()).0
            }
            None => Kept::of(&self.doc, None, None).0,
        };
        self.last_kept = Some((self.generation, Arc::new(next)));
    }

    fn hinted<R>(&mut self, ids: &[BlockId], span: Option<usize>, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.refresh_kept();
        let from = self.generation;
        let mut hint = StructuralHint::capture(&self.doc.blocks, ids, span, |id| self.path(id), from);
        let out = f(self);
        if self.generation != from {
            hint.finish(self.generation);
            if let Some(range) = hint.refresh_range(self.doc.blocks.len()) {
                self.places.borrow_mut().refresh(&self.doc.blocks, range);
            }
            self.last_hint = Some(hint);
        }
        out
    }

    pub fn text_edits_since(&self, since: u64) -> Option<&[BlockId]> {
        self.trail.text_edits_since(since, self.generation)
    }

    pub fn changes_since(&self, since: u64) -> Option<Changes> {
        if self.composition.is_some() {
            return None;
        }
        let mut c = perf_trail::changes_since(
            &self.doc,
            self.generation,
            since,
            &self.trail,
            self.last_kept.as_ref().map(|(g, k)| (*g, k.as_ref())),
            self.last_hint.as_ref(),
            |id| self.block(id),
        )?;
        if !c.shape {
            c.headings = c.ids.iter().any(|id| self.block(*id).is_some_and(|b| matches!(b.kind, BlockKind::Heading { .. })));
        }
        Some(c)
    }

    pub fn append_loaded(&mut self, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        fn has_any_id(b: &Block, seen: &HashSet<BlockId>) -> bool {
            if seen.contains(&b.id) {
                return true;
            }
            if b.children.iter().any(|c| has_any_id(c, seen)) {
                return true;
            }
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    if cell.blocks.iter().any(|cb| has_any_id(cb, seen)) {
                        return true;
                    }
                }
            }
            false
        }
        fn record_ids(b: &Block, existing: &mut HashSet<BlockId>, loaded: &mut HashSet<BlockId>) {
            existing.insert(b.id);
            loaded.insert(b.id);
            for c in &b.children {
                record_ids(c, existing, loaded);
            }
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    for cb in &cell.blocks {
                        record_ids(cb, existing, loaded);
                    }
                }
            }
        }
        let mut existing = HashSet::with_capacity_and_hasher(
            self.doc.blocks.len() + self.loaded_tail_ids.len(),
            Default::default(),
        );
        self.doc.for_each_block(|b| {
            existing.insert(b.id);
        });
        existing.extend(self.loaded_tail_ids.iter().copied());
        let mut fresh = Vec::with_capacity(blocks.len());
        for b in blocks {
            if has_any_id(&b, &existing) {
                continue;
            }
            record_ids(&b, &mut existing, &mut self.loaded_tail_ids);
            fresh.push(b);
        }
        if fresh.is_empty() {
            return;
        }
        if !self.undo.is_empty() || !self.redo.is_empty() {
            let extra_bytes = blocks_bytes(&fresh);
            for entry in &mut self.undo {
                if let HistoryEntry::Full(snap_arc) = entry {
                    let snap = std::sync::Arc::make_mut(snap_arc);
                    snap.doc.blocks.extend(fresh.clone());
                    snap.bytes = snap.bytes.saturating_add(extra_bytes);
                    self.undo_bytes = self.undo_bytes.saturating_add(extra_bytes);
                }
            }
            for entry in &mut self.redo {
                if let HistoryEntry::Full(snap_arc) = entry {
                    let snap = std::sync::Arc::make_mut(snap_arc);
                    snap.doc.blocks.extend(fresh.clone());
                    snap.bytes = snap.bytes.saturating_add(extra_bytes);
                }
            }
        }
        let start = self.doc.blocks.len();
        self.doc.blocks.extend(fresh);
        let end = self.doc.blocks.len();
        self.places.borrow_mut().refresh(&self.doc.blocks, start..end);
        self.bump_structural();
        self.trail.clear();
        self.last_kept = None;
    }

    fn block_text_flags(&self, id: BlockId) -> TextFlags {
        if id == TITLE {
            return Self::text_flags_of(false, &self.doc.title);
        }
        let Some(b) = self.block(id) else {
            return TextFlags::default();
        };
        let heading = matches!(b.kind, BlockKind::Heading { .. });
        if b.kind.has_text() {
            Self::text_flags_of(heading, &b.text)
        } else {
            TextFlags { heading, ..Default::default() }
        }
    }

    fn text_flags_of(heading: bool, t: &RichText) -> TextFlags {
        let mut flags = TextFlags { heading, ..Default::default() };
        for r in &t.runs {
            if !r.marks.comments.is_empty() {
                flags.has_comment = true;
            }
            if let Some(inl) = &r.marks.inline && inl.equation().is_some() {
                flags.has_eq = true;
            }
        }
        flags
    }

    fn finish_text_edit(&mut self, id: BlockId, before: TextFlags, committed: bool) {
        self.display_gen = self.display_gen.wrapping_add(1);
        if committed {
            let from = self.generation;
            self.generation = from.wrapping_add(1);
            self.trail.note_text(from, self.generation, id);
            self.last_hint = None;
            let after = self.block_text_flags(id);
            if before.heading || after.heading || id == TITLE {
                self.toc_gen = self.toc_gen.wrapping_add(1);
            }
            if before.has_eq || after.has_eq {
                self.eq_gen = self.eq_gen.wrapping_add(1);
            }
            if before.has_comment || after.has_comment {
                self.comment_gen = self.comment_gen.wrapping_add(1);
            }
        }
        const MAX_DIRTY_LOG: usize = 64;
        if self.dirty_text_log.len() >= MAX_DIRTY_LOG {
            let drop_n = MAX_DIRTY_LOG / 2;
            self.dirty_text_log.drain(..drop_n);
            self.dirty_text_base = self.dirty_text_log[0].0.wrapping_sub(1);
        }
        self.dirty_text_log.push((self.display_gen, id));
    }

    pub fn dirty_text_log_since(&self, display_gen: u64) -> Option<&[(u64, BlockId)]> {
        if display_gen == self.display_gen {
            return Some(&[]);
        }
        if display_gen < self.dirty_text_base || display_gen > self.display_gen {
            return None;
        }
        let i = self.dirty_text_log.partition_point(|&(g, _)| g <= display_gen);
        Some(&self.dirty_text_log[i..])
    }

    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    pub fn composition_range(&self) -> Option<(BlockId, Range<usize>)> {
        self.composition.as_ref().map(|c| (c.block, c.range.clone()))
    }

    pub fn composition_orig(&self) -> Option<(BlockId, Range<usize>)> {
        self.composition.as_ref().map(|c| (c.block, c.orig_range.clone()))
    }

    pub fn committed_doc(&self) -> std::borrow::Cow<'_, Document> {
        let Some(comp) = &self.composition else {
            return std::borrow::Cow::Borrowed(&self.doc);
        };
        let mut doc = self.doc.clone();
        if comp.block == TITLE {
            doc.title = comp.prev_text.clone();
        } else if let Some(p) = self.path(comp.block)
            && let Some(b) = block_at_mut(&mut doc.blocks, &p)
        {
            b.text = comp.prev_text.clone();
        }
        std::borrow::Cow::Owned(doc)
    }

    pub fn preview_composition(
        &mut self,
        block: BlockId,
        range: Range<usize>,
        preedit: &str,
        new_sel: Option<Range<usize>>,
    ) -> bool {
        if block != TITLE && self.is_hidden(block) {
            return false;
        }
        if let Some(cur) = self.composition.as_ref()
            && cur.block != block
        {
            self.finish_composition();
        }
        let Some((start, end)) = self.text_of(block).map(|t| {
            let old_len = t.len();
            let start = t.text.floor_char_boundary(range.start.min(old_len));
            let end = t.text.floor_char_boundary(range.end.min(old_len)).max(start);
            (start, end)
        }) else {
            return false;
        };
        if self.composition.is_none() {
            if preedit.is_empty() && start == end {
                return false;
            }
            let prev_text = self.text_of(block).unwrap().clone();
            let prev_sel = self.sel;
            let prev_extra_sels = std::mem::take(&mut self.extra_sels);
            self.block_sel = None;
            self.cell_sel = None;
            let marks = self.pending_marks.clone().unwrap_or_else(|| prev_text.marks_at(start));
            let marks = if self.is_code(block) || block == TITLE { Marks::default() } else { marks };
            let t = self.text_mut(block).unwrap();
            t.replace_plain(start..end, preedit, marks);
            let comp_range = start..start + preedit.len();
            self.sel = Self::composition_sel(block, &t.text, start, comp_range.end, new_sel);
            self.composition = Some(Composition {
                block,
                prev_text,
                prev_sel,
                prev_extra_sels,
                orig_range: start..end,
                range: comp_range,
            });
            self.finish_text_edit(block, TextFlags::default(), false);
            return true;
        }
        if preedit.is_empty() {
            let orig_empty = self.composition.as_ref().is_some_and(|c| c.orig_range.is_empty());
            if orig_empty {
                return self.cancel_composition();
            }
            return self.commit_composition("");
        }
        self.block_sel = None;
        self.cell_sel = None;
        let marks = self.pending_marks.clone().unwrap_or_else(|| self.text_of(block).unwrap().marks_at(start));
        let marks = if self.is_code(block) || block == TITLE { Marks::default() } else { marks };
        let t = self.text_mut(block).unwrap();
        t.replace_plain(start..end, preedit, marks);
        let comp_range = start..start + preedit.len();
        self.sel = Self::composition_sel(block, &t.text, start, comp_range.end, new_sel);
        if let Some(c) = &mut self.composition {
            c.range = comp_range;
        }
        self.finish_text_edit(block, TextFlags::default(), false);
        true
    }

    fn composition_sel(block: BlockId, text: &str, base: usize, default_end: usize, new_sel: Option<Range<usize>>) -> Selection {
        let clamp = |off: usize| text.floor_char_boundary(off.min(text.len()));
        match new_sel {
            Some(ns) => Selection {
                anchor: Pos::new(block, clamp(base.saturating_add(ns.start))),
                head: Pos::new(block, clamp(base.saturating_add(ns.end))),
            },
            None => Selection::caret(Pos::new(block, clamp(default_end))),
        }
    }

    pub fn commit_composition(&mut self, text: &str) -> bool {
        let Some(comp) = self.composition.take() else { return false };
        if self.text_of(comp.block).is_none() { return false }
        let heading = comp.block != TITLE && matches!(self.kind_of(comp.block), Some(BlockKind::Heading { .. }));
        let before = Self::text_flags_of(heading, &comp.prev_text);
        if let Some(t) = self.text_mut(comp.block) {
            *t = comp.prev_text;
        }
        self.sel = comp.prev_sel;
        if !comp.prev_extra_sels.is_empty() {
            self.extra_sels = comp.prev_extra_sels;
            self.block_sel = None;
            self.cell_sel = None;
            self.multi_insert_text(text);
            return true;
        }
        self.extra_sels.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.checkpoint_text_block(EditKind::Typing, comp.block);
        let keep_ann = self.pending_marks.as_ref().is_some_and(|m| m.annotation.is_some());
        let marks = self.pending_marks.take().unwrap_or_else(|| self.text_of(comp.block).map(|t| t.marks_at(comp.orig_range.start)).unwrap_or_default());
        let marks = if self.is_code(comp.block) || comp.block == TITLE { Marks::default() } else { marks };
        if keep_ann && marks.annotation.is_some() {
            self.pending_marks = Some(marks.clone());
        }
        let t = self.text_mut(comp.block).unwrap();
        let end = t.text.floor_char_boundary(comp.orig_range.end.min(t.len()));
        let start = t.text.floor_char_boundary(comp.orig_range.start.min(end));
        t.replace_plain(start..end, text, marks);
        self.sel = Selection::caret(Pos::new(comp.block, start + text.len()));
        self.finish_text_edit(comp.block, before, true);
        true
    }

    pub fn finish_composition(&mut self) -> bool {
        let Some(comp) = self.composition.take() else { return false };
        let heading = comp.block != TITLE && matches!(self.kind_of(comp.block), Some(BlockKind::Heading { .. }));
        let before = Self::text_flags_of(heading, &comp.prev_text);
        let cur_sel = self.sel;
        let cur_text = match self.text_mut(comp.block) {
            Some(t) => std::mem::replace(t, comp.prev_text),
            None => return false,
        };
        self.sel = comp.prev_sel;
        self.checkpoint_text_block(EditKind::Typing, comp.block);
        if let Some(t) = self.text_mut(comp.block) {
            *t = cur_text;
        }
        self.sel = cur_sel;
        self.extra_sels.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        self.finish_text_edit(comp.block, before, true);
        true
    }

    pub fn cancel_composition(&mut self) -> bool {
        let Some(comp) = self.composition.take() else { return false };
        if self.text_of(comp.block).is_none() { return false }
        if let Some(t) = self.text_mut(comp.block) {
            *t = comp.prev_text;
        }
        self.sel = comp.prev_sel;
        self.extra_sels = comp.prev_extra_sels;
        self.block_sel = None;
        self.cell_sel = None;
        self.finish_text_edit(comp.block, TextFlags::default(), false);
        true
    }

    pub fn for_each_visible_text_block(&self, mut f: impl FnMut(usize, BlockId, &RichText) -> bool) {
        let mut idx = 0usize;
        if !f(idx, TITLE, &self.doc.title) {
            return;
        }
        idx += 1;
        fn walk<F: FnMut(usize, BlockId, &RichText) -> bool>(blocks: &[Block], idx: &mut usize, f: &mut F) -> bool {
            let mut hide_below: Option<u8> = None;
            for b in blocks {
                if let Some(level) = hide_below {
                    match b.kind {
                        BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                        _ => continue,
                    }
                }
                if b.kind.has_text() {
                    let i = *idx;
                    *idx += 1;
                    if !f(i, b.id, &b.text) {
                        return false;
                    }
                    if let BlockKind::Heading { level, .. } = b.kind
                        && b.folded
                    {
                        hide_below = Some(level);
                    }
                    if !b.folded && !b.children.is_empty() && !walk(&b.children, idx, f) {
                        return false;
                    }
                } else if b.kind.is_container() {
                    if !walk(&b.children, idx, f) {
                        return false;
                    }
                } else if let BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            if !walk(&cell.blocks, idx, f) {
                                return false;
                            }
                        }
                    }
                } else {
                    *idx += 1;
                }
            }
            true
        }
        walk(&self.doc.blocks, &mut idx, &mut f);
    }

    pub fn parent_of(&self, id: BlockId) -> Option<&Block> {
        self.with_path(id, |p| parent_path(p).and_then(|pp| block_at(&self.doc.blocks, pp))).flatten()
    }

    pub fn in_picture_row(&self, id: BlockId) -> bool {
        self.parent_of(id).filter(|c| matches!(c.kind, BlockKind::Column { .. }))
            .and_then(|c| self.parent_of(c.id)).is_some_and(crate::picture::picture_row)
    }

    pub fn is_in_table(&self, id: BlockId) -> bool {
        self.with_path(id, |p| p.iter().any(|s| matches!(s, Seg::Cell(..)))).unwrap_or(false)
    }

    pub(crate) fn with_units<R>(&self, f: impl FnOnce(&[Unit]) -> R) -> R {
        let key = (self.struct_gen, self.doc.blocks.len());
        {
            let cache = self.units_cache.0.borrow();
            if let Some(c) = cache.as_ref()
                && (c.struct_gen, c.blocks_len) == key
            {
                return f(&c.units);
            }
        }
        let fresh = units(&self.doc);
        if let Ok(mut cache) = self.units_cache.0.try_borrow_mut() {
            *cache = Some(CachedUnits {
                struct_gen: key.0,
                blocks_len: key.1,
                units: fresh,
                positions: None,
            });
            drop(cache);
            let cache = self.units_cache.0.borrow();
            f(&cache.as_ref().unwrap().units)
        } else {
            f(&fresh)
        }
    }

    pub(crate) fn with_units_and_pos<R>(&self, f: impl FnOnce(&[Unit], &HashMap<BlockId, usize>) -> R) -> R {
        let key = (self.struct_gen, self.doc.blocks.len());
        {
            let cache = self.units_cache.0.borrow();
            if let Some(c) = cache.as_ref()
                && (c.struct_gen, c.blocks_len) == key
                && let Some(pos) = c.positions.as_ref()
            {
                return f(&c.units, pos);
            }
        }
        if let Ok(mut cache) = self.units_cache.0.try_borrow_mut() {
            let valid = cache.as_ref().is_some_and(|c| (c.struct_gen, c.blocks_len) == key);
            if !valid {
                let fresh = units(&self.doc);
                let pos = unit_positions(&fresh);
                *cache = Some(CachedUnits {
                    struct_gen: key.0,
                    blocks_len: key.1,
                    units: fresh,
                    positions: Some(pos),
                });
            } else if let Some(c) = cache.as_mut()
                && c.positions.is_none()
            {
                c.positions = Some(unit_positions(&c.units));
            }
        } else {
            let cache = self.units_cache.0.borrow();
            if let Some(c) = cache.as_ref()
                && (c.struct_gen, c.blocks_len) == key
            {
                let pos = unit_positions(&c.units);
                return f(&c.units, &pos);
            }
            let fresh = units(&self.doc);
            let pos = unit_positions(&fresh);
            return f(&fresh, &pos);
        }
        let cache = self.units_cache.0.borrow();
        let c = cache.as_ref().unwrap();
        f(&c.units, c.positions.as_ref().unwrap())
    }

    pub fn units(&self) -> Vec<Unit> {
        self.with_units(|us| us.to_vec())
    }

    fn unit_index(&self, units: &[Unit], id: BlockId) -> Option<usize> {
        units.iter().position(|u| u.id == id)
    }

    pub fn len_of(&self, id: BlockId) -> usize {
        self.text_of(id).map(|t| t.len()).unwrap_or(0)
    }

    pub fn ordered(&self) -> (Pos, Pos) {
        let s = self.sel;
        if s.anchor.block == s.head.block {
            if s.anchor.offset <= s.head.offset { (s.anchor, s.head) } else { (s.head, s.anchor) }
        } else {
            self.with_units_and_pos(|_, pos| {
                let a = pos.get(&s.anchor.block).copied().unwrap_or(0);
                let h = pos.get(&s.head.block).copied().unwrap_or(0);
                if a <= h { (s.anchor, s.head) } else { (s.head, s.anchor) }
            })
        }
    }

    pub fn ordered_in(&self, us: &[Unit]) -> (Pos, Pos) {
        let s = self.sel;
        if s.anchor.block == s.head.block {
            return self.ordered();
        }
        let a = self.unit_index(us, s.anchor.block).unwrap_or(0);
        let h = self.unit_index(us, s.head.block).unwrap_or(0);
        if a <= h { (s.anchor, s.head) } else { (s.head, s.anchor) }
    }

    pub fn range_in(&self, id: BlockId, units: &[Unit]) -> Option<Range<usize>> {
        let (s, e) = self.ordered_in(units);
        if s.block == e.block {
            return (s.block == id).then_some(s.offset..e.offset);
        }
        let si = self.unit_index(units, s.block)?;
        let ei = self.unit_index(units, e.block)?;
        let i = self.unit_index(units, id)?;
        if i < si || i > ei {
            return None;
        }
        let len = self.len_of(id);
        let a = if i == si { s.offset } else { 0 };
        let b = if i == ei { e.offset } else { len };
        Some(a..b)
    }

    pub fn atomic_selected(&self, id: BlockId, units: &[Unit]) -> bool {
        let (s, e) = self.ordered_in(units);
        if s.block == id && e.block == id {
            return true;
        }
        let (Some(si), Some(ei), Some(i)) =
            (self.unit_index(units, s.block), self.unit_index(units, e.block), self.unit_index(units, id))
        else {
            return false;
        };
        si != ei && i >= si && i <= ei
    }

    pub fn selection_holds(&self, pos: Pos) -> bool {
        if self.block_sel.is_some() {
            return self.block_sel_ids().contains(&pos.block);
        }
        if self.sel.is_collapsed() {
            return false;
        }
        if self.sel.anchor.block == self.sel.head.block {
            if pos.block != self.sel.head.block {
                return false;
            }
            let (lo, hi) = if self.sel.anchor.offset <= self.sel.head.offset {
                (self.sel.anchor.offset, self.sel.head.offset)
            } else {
                (self.sel.head.offset, self.sel.anchor.offset)
            };
            return pos.offset >= lo && pos.offset <= hi;
        }
        let us = self.units();
        self.range_in(pos.block, &us).is_some_and(|r| pos.offset >= r.start && pos.offset <= r.end)
    }

    pub fn selected_text(&self) -> String {
        if !self.extra_sels.is_empty() && !self.in_block_mode() && self.cell_sel.is_none() {
            return self.multi_selected_text(false);
        }
        self.selection_text(false)
    }

    fn selection_text_for(&self, sel: Selection, copying: bool) -> String {
        if sel.anchor.block == sel.head.block {
            let id = sel.head.block;
            let Some(t) = self.text_of(id) else { return String::new() };
            let (a, b) = if sel.anchor.offset <= sel.head.offset {
                (sel.anchor.offset, sel.head.offset)
            } else {
                (sel.head.offset, sel.anchor.offset)
            };
            let mut out = String::new();
            if copying
                && a == 0
                && b == t.len()
                && self.block(id).is_some_and(|blk| matches!(blk.kind, BlockKind::Ordered { .. }))
                && let Some(&marker) = copy_markers(&self.doc.blocks).get(&id)
            {
                out.push_str(&marker.text());
            }
            out.push_str(&t.slice(a.min(b)..b).plain_text());
            return out;
        }
        let us = self.units();
        let (s, e) = self.ordered_sel_in(sel, &us);
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        let end_i = ei.max(si);
        let mut out = String::new();
        for u in &us[si..=end_i] {
            if !u.text { continue; }
            let Some(t) = self.text_of(u.id) else { continue };
            let a = if u.id == s.block { s.offset } else { 0 };
            let b = if u.id == e.block { e.offset } else { t.len() };
            if !out.is_empty() { out.push('\n'); }
            out.push_str(&t.slice(a.min(b)..b).plain_text());
        }
        out
    }

    fn multi_selected_text(&self, copying: bool) -> String {
        self.all_selections()
            .into_iter()
            .map(|sel| self.selection_text_for(sel, copying))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn selection_text(&self, copying: bool) -> String {
        if self.sel.anchor.block == self.sel.head.block {
            let id = self.sel.head.block;
            let Some(t) = self.text_of(id) else { return String::new() };
            let (a, b) = if self.sel.anchor.offset <= self.sel.head.offset {
                (self.sel.anchor.offset, self.sel.head.offset)
            } else {
                (self.sel.head.offset, self.sel.anchor.offset)
            };
            let mut out = String::new();
            if copying
                && a == 0
                && b == t.len()
                && self.block(id).is_some_and(|blk| matches!(blk.kind, BlockKind::Ordered { .. }))
                && let Some(&marker) = copy_markers(&self.doc.blocks).get(&id)
            {
                out.push_str(&marker.text());
            }
            out.push_str(&t.slice(a.min(b)..b).plain_text());
            return out;
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        let end_i = ei.max(si);
        let index = (end_i - si >= 64).then(|| block_index(&self.doc));
        let mut markers = None;
        let mut out = String::new();
        let text_of_unit = |id: BlockId| -> Option<&RichText> {
            if id == TITLE {
                Some(&self.doc.title)
            } else if let Some(idx) = &index {
                idx.get(&id).map(|b| &b.text)
            } else {
                self.text_of(id)
            }
        };
        let is_ordered = |id: BlockId| -> bool {
            if let Some(idx) = &index {
                idx.get(&id).is_some_and(|b| matches!(b.kind, BlockKind::Ordered { .. }))
            } else {
                self.block(id).is_some_and(|b| matches!(b.kind, BlockKind::Ordered { .. }))
            }
        };
        let mut k = si;
        while k <= end_i {
            let u = &us[k];
            if !u.text {
                k += 1;
                continue;
            }
            if copying && let Some((tid, _, _)) = self.cell_of(u.id) {
                let mut end_k = k;
                let mut cell_texts: HashMap<(usize, usize), Vec<String>> = HashMap::default();
                let mut min_r = usize::MAX;
                let mut max_r = 0;
                let mut min_c = usize::MAX;
                let mut max_c = 0;
                while end_k <= end_i {
                    let uk = &us[end_k];
                    if !uk.text {
                        if self.cell_of(uk.id).is_some_and(|(t, _, _)| t == tid) {
                            end_k += 1;
                            continue;
                        }
                        break;
                    }
                    let Some((t, r, c)) = self.cell_of(uk.id) else { break };
                    if t != tid { break; }
                    if let Some(txt) = text_of_unit(uk.id) {
                        let a = if uk.id == s.block { s.offset } else { 0 };
                        let b = if uk.id == e.block { e.offset } else { txt.len() };
                        let mut piece = String::new();
                        if a == 0 && b == txt.len() && is_ordered(uk.id)
                            && let Some(&marker) = markers.get_or_insert_with(|| copy_markers(&self.doc.blocks)).get(&uk.id)
                        {
                            piece.push_str(&marker.text());
                        }
                        piece.push_str(&txt.slice(a.min(b)..b).plain_text());
                        min_r = min_r.min(r);
                        max_r = max_r.max(r);
                        min_c = min_c.min(c);
                        max_c = max_c.max(c);
                        cell_texts.entry((r, c)).or_default().push(piece);
                    }
                    end_k += 1;
                }
                if cell_texts.len() > 1 {
                    let cols = max_c - min_c + 1;
                    let mut rows: Vec<Vec<String>> = Vec::with_capacity(max_r - min_r + 1);
                    for r in min_r..=max_r {
                        let mut row = Vec::with_capacity(cols);
                        for c in min_c..=max_c {
                            let val = cell_texts
                                .get(&(r, c))
                                .map(|parts| parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("<br>"))
                                .unwrap_or_default();
                            row.push(val);
                        }
                        rows.push(row);
                    }
                    let aligns: Vec<Align> = match self.table(tid) {
                        Some(tbl) => (min_c..=max_c).map(|c| table_col_align(tbl, c)).collect(),
                        None => vec![Align::Left; cols],
                    };
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&markdown_pipe_table_from_rows(&rows, &aligns));
                    k = end_k;
                    continue;
                }
            }
            let Some(t) = text_of_unit(u.id) else {
                k += 1;
                continue;
            };
            let a = if u.id == s.block { s.offset } else { 0 };
            let b = if u.id == e.block { e.offset } else { t.len() };
            if !out.is_empty() {
                out.push('\n');
            }
            if copying && a == 0 && b == t.len() && is_ordered(u.id)
                && let Some(&marker) = markers.get_or_insert_with(|| copy_markers(&self.doc.blocks)).get(&u.id)
            {
                out.push_str(&marker.text());
            }
            out.push_str(&t.slice(a.min(b)..b).plain_text());
            k += 1;
        }
        out
    }

    pub fn format_json_selection(&mut self, format: JsonFormat) -> Result<bool, JsonFormatError> {
        let (mut start, mut end) = self.ordered();
        if start == end && !self.in_block_mode() && self.cell_sel.is_none()
            && let Some(b) = self.block(start.block).filter(|b| matches!(b.kind, BlockKind::Code { .. })) {
            (start, end) = (Pos::new(b.id, 0), Pos::new(b.id, b.text.len()));
        }
        let source = self.json_source(start, end).ok_or(JsonFormatError::Selection)?;
        let replacement = json::format(&source, format)?;
        if source.text == replacement.text { return Ok(false); }

        let backward = self.sel.head == start;
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.extra_sels.clear();
        self.pending_marks = None;
        self.typed_in_equation = None;
        let start = if start.block == end.block {
            self.text_mut(start.block).unwrap().replace(start.offset..end.offset, &replacement);
            start
        } else {
            let start = self.delete_selection_inner();
            self.text_mut(start.block).unwrap().replace(start.offset..start.offset, &replacement);
            start
        };
        let end = Pos::new(start.block, start.offset + replacement.len());
        self.sel = if backward { Selection { anchor: end, head: start } } else { Selection { anchor: start, head: end } };
        Ok(true)
    }

    fn json_source(&self, start: Pos, end: Pos) -> Option<RichText> {
        if start == end || self.in_block_mode() || self.cell_sel.is_some() { return None; }
        let (a, b) = (self.path(start.block)?, self.path(end.block)?);
        let (siblings, first) = siblings_at(&self.doc.blocks, &a)?;
        let (end_siblings, last) = siblings_at(&self.doc.blocks, &b)?;
        if !std::ptr::eq(siblings, end_siblings) { return None; }
        let blocks = siblings.get(first..=last)?;
        let single = blocks.len() == 1;
        let mut out = RichText::default();
        for block in blocks {
            if !matches!(block.kind, BlockKind::Text) && !(single && matches!(block.kind, BlockKind::Code { .. })) { return None; }
            if !single && !block.children.is_empty() { return None; }
            let lo = if block.id == start.block { start.offset } else { 0 };
            let hi = if block.id == end.block { end.offset } else { block.text.len() };
            block.text.text.get(lo..hi)?;
            let part = block.text.slice(lo..hi);
            for (range, marks) in part.spans() {
                if *marks == Marks::default() { continue; }
                let link = marks.link.as_deref()?;
                let label = &part.text[range];
                if *marks != (Marks { link: Some(link.to_string()), ..Marks::default() })
                    || crate::paste::bare_url(label) != Some(label.len())
                    || (link != label && !(label.starts_with("www.") && link.strip_prefix("https://") == Some(label))) {
                    return None;
                }
            }
            if block.id != start.block { out.push("\n", Marks::default()); }
            out.append(&part);
        }
        Some(out)
    }

    pub fn caret_on_atomic(&self) -> bool {
        self.cell_sel.is_none() && !self.in_block_mode() && self.sel.is_collapsed() && self.sel.head.block != TITLE && self.text_of(self.sel.head.block).is_none()
    }

    pub fn copied(&self) -> Option<(String, Vec<Block>)> {
        let cells = self.cell_sel.is_some();
        if !self.extra_sels.is_empty() && !self.in_block_mode() && !cells {
            let all = self.all_selections();
            if all.iter().all(Selection::is_collapsed) {
                return None;
            }
            let text = self.multi_selected_text(true);
            let blocks = all
                .into_iter()
                .map(|sel| {
                    let s = self.selection_text_for(sel, false);
                    Block::new(BlockKind::Text, RichText::plain(s))
                })
                .collect();
            return Some((text, blocks));
        }
        let blocks = if cells { self.selected_cells_content() } else { self.selected_blocks_content() };
        let text = if self.in_block_mode() || cells || self.caret_on_atomic() {
            let markers = copy_markers(if cells { &blocks } else { &self.doc.blocks });
            plain_blocks_for_copy(&blocks, &markers)
        } else if self.sel.is_collapsed() {
            return None;
        } else {
            self.selection_text(true)
        };
        Some((text, blocks))
    }

    pub fn take_revision(&mut self, next: Document) {
        if next == self.doc { return }
        let old_units = self.units();
        let new_units = units(&next);
        let probe = Core::new(next.clone());
        let remap = |pos: Pos| {
            if pos.block == TITLE { return pos }
            let ix = old_units.iter().position(|u| u.id == pos.block).unwrap_or(0);
            let text = self.text_of(pos.block).map(|t| t.text.clone());
            let block = text.and_then(|t| new_units.iter().enumerate()
                .filter(|(_, u)| u.id != TITLE && probe.text_of(u.id).is_some_and(|v| v.text == t))
                .min_by_key(|(j, _)| j.abs_diff(ix)).map(|(_, u)| u))
                .or_else(|| new_units.get(ix)).or_else(|| new_units.last());
            Pos::new(block.map_or(TITLE, |u| u.id), pos.offset)
        };
        let head = remap(self.sel.head);
        let anchor = if self.sel.is_collapsed() { head } else { remap(self.sel.anchor) };
        let scope = |p: Pos| new_units.iter().find(|u| u.id == p.block).and_then(|u| u.scope);
        let sel = if scope(anchor) == scope(head) { Selection { anchor, head } } else { Selection::caret(head) };
        self.checkpoint(EditKind::Other);
        self.doc = next;
        if self.doc.blocks.is_empty() { self.doc.blocks.push(Block::text("")); }
        self.normalize();
        self.sel = sel;
        self.extra_sels.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        self.fix_selection();
    }

    fn trim_undo(&mut self) {
        while self.undo.len() > UNDO_STEPS || (self.undo_bytes > UNDO_BYTES && self.undo.len() > UNDO_MIN_STEPS) {
            let Some(old) = self.undo.pop_front() else { break };
            self.undo_bytes -= old.bytes();
        }
    }

    fn promote_group_to_full(&mut self) {
        if self.group.0 != Some(GroupState::Blocks) {
            return;
        }
        self.group.0 = Some(GroupState::Full);
        let Some(entry) = self.undo.pop_back() else {
            self.push_undo(HistoryEntry::Full(std::sync::Arc::new(Snapshot::new(
                self.doc.clone(),
                self.sel,
                self.extra_sels.clone(),
            ))));
            return;
        };
        self.undo_bytes -= entry.bytes();
        let (sel, extra_sels, patches) = match entry {
            HistoryEntry::BlockText { id, text, sel, .. } => (sel, vec![], vec![(id, text)]),
            HistoryEntry::Blocks { blocks, sel, extra_sels, .. } => (sel, extra_sels, blocks),
            full @ HistoryEntry::Full(_) => {
                self.push_undo(full);
                return;
            }
        };
        let mut pre_doc = self.doc.clone();
        for (id, orig_text) in patches {
            if id == TITLE {
                pre_doc.title = orig_text;
            } else if let Some(p) = self.inline_path(id)
                && let Some(b) = block_at_mut(&mut pre_doc.blocks, p.as_slice())
            {
                b.text = orig_text;
            }
        }
        self.push_undo(HistoryEntry::Full(std::sync::Arc::new(Snapshot::new(
            pre_doc,
            sel,
            extra_sels,
        ))));
    }

    pub fn checkpoint(&mut self, kind: EditKind) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.bump_structural();
        let now = Instant::now();
        let block = self.sel.head.block;
        match self.group.0 {
            Some(GroupState::Full) => {}
            Some(GroupState::Blocks) => {
                self.promote_group_to_full();
            }
            Some(GroupState::Empty) => {
                self.push_undo(HistoryEntry::Full(std::sync::Arc::new(Snapshot::new(
                    self.doc.clone(),
                    self.sel,
                    self.extra_sels.clone(),
                ))));
                self.group.0 = Some(GroupState::Full);
            }
            None => {
                let coalesce = matches!(
                    self.undo.back(),
                    Some(HistoryEntry::Full(snap)) if snap.extra_sels.len() == self.extra_sels.len()
                ) && matches!(
                    self.last_edit,
                    Some((k, t, b)) if k == kind && kind != EditKind::Other && b == block
                        && (kind == EditKind::Equation || now.duration_since(t) < Duration::from_millis(700))
                );
                if !coalesce {
                    self.push_undo(HistoryEntry::Full(std::sync::Arc::new(Snapshot::new(
                        self.doc.clone(),
                        self.sel,
                        self.extra_sels.clone(),
                    ))));
                }
            }
        }
        self.last_edit = Some((kind, now, block));
        self.redo.clear();
        self.dirty = true;
    }

    fn record_group_block(&mut self, id: BlockId) {
        let action = match self.undo.back() {
            Some(HistoryEntry::BlockText { id: prev_id, .. }) if *prev_id != id => 1u8,
            Some(HistoryEntry::Blocks { blocks, .. }) if !blocks.iter().any(|(bid, _)| *bid == id) => 2u8,
            _ => 0u8,
        };
        if action == 0 {
            return;
        }
        let Some(text) = self.text_of(id).cloned() else { return };
        if action == 1 {
            if let Some(HistoryEntry::BlockText { id: prev_id, text: prev_text, sel, bytes: old_bytes }) = self.undo.pop_back() {
                let blocks = vec![(prev_id, prev_text), (id, text)];
                let new_bytes = blocks_text_bytes(&blocks, &[]);
                self.undo.push_back(HistoryEntry::Blocks { blocks, sel, extra_sels: vec![], bytes: new_bytes });
                self.undo_bytes = self.undo_bytes - old_bytes + new_bytes;
            }
        } else if let Some(HistoryEntry::Blocks { blocks, bytes, .. }) = self.undo.back_mut() {
            let add = std::mem::size_of::<BlockId>() + rich_text_bytes(&text);
            blocks.push((id, text));
            *bytes += add;
            self.undo_bytes += add;
        }
        self.trim_undo();
    }

    fn checkpoint_text_block(&mut self, kind: EditKind, id: BlockId) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if self.text_of(id).is_none() {
            self.checkpoint(kind);
            return;
        }
        let now = Instant::now();
        match self.group.0 {
            Some(GroupState::Full) => {}
            Some(GroupState::Blocks) => {
                self.record_group_block(id);
            }
            Some(GroupState::Empty) => {
                let text = self.text_of(id).unwrap().clone();
                if self.extra_sels.is_empty() {
                    let bytes = rich_text_bytes(&text);
                    self.push_undo(HistoryEntry::BlockText { id, text, sel: self.sel, bytes });
                } else {
                    let blocks = vec![(id, text)];
                    let extra_sels = self.extra_sels.clone();
                    let bytes = blocks_text_bytes(&blocks, &extra_sels);
                    self.push_undo(HistoryEntry::Blocks { blocks, sel: self.sel, extra_sels, bytes });
                }
                self.group.0 = Some(GroupState::Blocks);
            }
            None => {
                if !self.extra_sels.is_empty() {
                    self.checkpoint_text_blocks(kind, &[id]);
                    return;
                }
                let can_coalesce_entry = matches!(kind, EditKind::Typing | EditKind::Delete)
                    && match self.undo.back() {
                        Some(HistoryEntry::Full(snap)) => snap.extra_sels.is_empty(),
                        Some(HistoryEntry::BlockText { id: prev_id, .. }) => *prev_id == id,
                        Some(HistoryEntry::Blocks { .. }) | None => false,
                    };
                let coalesce = can_coalesce_entry
                    && matches!(
                        self.last_edit,
                        Some((k, t, b)) if k == kind && b == id && now.duration_since(t) < Duration::from_millis(700)
                    );
                if !coalesce {
                    let text = self.text_of(id).unwrap().clone();
                    let bytes = rich_text_bytes(&text);
                    self.push_undo(HistoryEntry::BlockText { id, text, sel: self.sel, bytes });
                }
            }
        }
        self.last_edit = Some((kind, now, id));
        self.redo.clear();
        self.dirty = true;
    }

    fn checkpoint_text_blocks(&mut self, kind: EditKind, ids: &[BlockId]) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if ids.is_empty() || ids.iter().any(|&id| self.text_of(id).is_none()) {
            self.checkpoint(kind);
            return;
        }
        let now = Instant::now();
        let block = self.sel.head.block;
        match self.group.0 {
            Some(GroupState::Full) => {}
            Some(GroupState::Blocks) => {
                for &id in ids {
                    self.record_group_block(id);
                }
            }
            Some(GroupState::Empty) => {
                let mut blocks: Vec<(BlockId, RichText)> = Vec::with_capacity(ids.len());
                for &id in ids {
                    if !blocks.iter().any(|(bid, _)| *bid == id) {
                        blocks.push((id, self.text_of(id).unwrap().clone()));
                    }
                }
                if blocks.len() == 1 && self.extra_sels.is_empty() {
                    let (id, text) = blocks.pop().unwrap();
                    let bytes = rich_text_bytes(&text);
                    self.push_undo(HistoryEntry::BlockText { id, text, sel: self.sel, bytes });
                } else {
                    let extra_sels = self.extra_sels.clone();
                    let bytes = blocks_text_bytes(&blocks, &extra_sels);
                    self.push_undo(HistoryEntry::Blocks { blocks, sel: self.sel, extra_sels, bytes });
                }
                self.group.0 = Some(GroupState::Blocks);
            }
            None => {
                let can_coalesce_entry = matches!(kind, EditKind::Typing | EditKind::Delete)
                    && match self.undo.back() {
                        Some(HistoryEntry::Full(snap)) => snap.extra_sels.len() == self.extra_sels.len(),
                        Some(HistoryEntry::BlockText { id: prev_id, .. }) => {
                            self.extra_sels.is_empty() && ids.iter().all(|&id| id == *prev_id)
                        }
                        Some(HistoryEntry::Blocks { blocks, extra_sels, .. }) => {
                            extra_sels.len() == self.extra_sels.len()
                                && ids.iter().all(|id| blocks.iter().any(|(bid, _)| bid == id))
                        }
                        None => false,
                    };
                let coalesce = can_coalesce_entry
                    && matches!(
                        self.last_edit,
                        Some((k, t, b)) if k == kind && b == block && now.duration_since(t) < Duration::from_millis(700)
                    );
                if !coalesce {
                    let mut blocks: Vec<(BlockId, RichText)> = Vec::with_capacity(ids.len());
                    for &id in ids {
                        if !blocks.iter().any(|(bid, _)| *bid == id) {
                            blocks.push((id, self.text_of(id).unwrap().clone()));
                        }
                    }
                    if blocks.len() == 1 && self.extra_sels.is_empty() {
                        let (id, text) = blocks.pop().unwrap();
                        let bytes = rich_text_bytes(&text);
                        self.push_undo(HistoryEntry::BlockText { id, text, sel: self.sel, bytes });
                    } else {
                        let extra_sels = self.extra_sels.clone();
                        let bytes = blocks_text_bytes(&blocks, &extra_sels);
                        self.push_undo(HistoryEntry::Blocks { blocks, sel: self.sel, extra_sels, bytes });
                    }
                }
            }
        }
        self.last_edit = Some((kind, now, block));
        self.redo.clear();
        self.dirty = true;
    }

    pub fn restore(&mut self, doc: Document) {
        self.composition = None;
        self.bump_structural();
        self.doc = doc;
        if self.doc.blocks.is_empty() {
            self.doc.blocks.push(Block::text(""));
        }
        self.undo.clear();
        self.undo_bytes = 0;
        self.redo.clear();
        self.loaded_tail_ids.clear();
        self.places.get_mut().fill(&self.doc.blocks);
        self.trail.clear();
        self.last_kept = None;
        self.last_hint = None;
        self.extra_sels.clear();
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        self.last_edit = None;
        if self.group.0.is_some() { self.group.0 = Some(GroupState::Empty); }
        self.dirty = false;
        self.fix_selection();
    }

    pub fn relink_image(&mut self, from: &str, to: &str) -> bool {
        fn walk(blocks: &mut [Block], from: &str, to: &str) -> bool {
            let mut hit = false;
            for b in blocks {
                hit |= walk(&mut b.children, from, to);
                match &mut b.kind {
                    BlockKind::Image { src, .. } if src == from => { *src = to.to_string(); hit = true; }
                    BlockKind::Table(t) => for cell in t.rows.iter_mut().flatten() { hit |= walk(&mut cell.blocks, from, to); },
                    _ => {}
                }
            }
            hit
        }
        let has = |doc: &Document| { let mut n = false; doc.for_each_block(|b| n |= matches!(&b.kind, BlockKind::Image { src, .. } if src == from)); n };
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if let HistoryEntry::Full(s) = entry && has(&s.doc) {
                walk(&mut std::sync::Arc::make_mut(s).doc.blocks, from, to);
            }
        }
        let hit = walk(&mut self.doc.blocks, from, to);
        if hit { self.bump_structural(); }
        hit
    }

    pub fn relink_files(&mut self, to: &dyn Fn(&str) -> Option<String>) -> bool {
        let has = |doc: &Document| doc.links().iter().any(|l| to(l).is_some());
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match entry {
                HistoryEntry::Full(s) => {
                    if has(&s.doc) { std::sync::Arc::make_mut(s).doc.map_links(&mut |l| to(l)); }
                }
                HistoryEntry::BlockText { text, .. } => map_text_links(text, to),
                HistoryEntry::Blocks { blocks, .. } => {
                    for (_, text) in blocks {
                        map_text_links(text, to);
                    }
                }
            }
        }
        if let Some(comp) = &mut self.composition {
            map_text_links(&mut comp.prev_text, to);
        }
        let hit = self.doc.map_links(&mut |l| to(l));
        if hit { self.bump_structural(); }
        hit
    }

    pub fn asset_refs(&self) -> Vec<String> {
        fn take_text(t: &RichText, out: &mut Vec<String>) {
            out.extend(t.runs.iter().filter_map(|r| r.marks.inline.as_ref().and_then(Inline::file)).map(|f| f.src.clone()));
        }
        fn take(doc: &Document, out: &mut Vec<String>) {
            out.extend(doc.cover.as_ref().map(|c| c.src.clone()));
            doc.for_each_block(|b| {
                match &b.kind {
                    BlockKind::Image { src, .. } | BlockKind::File(FileBlock { src, .. }) => out.push(src.clone()),
                    BlockKind::DataTable(t) => out.push(t.src.clone()),
                    _ => {}
                }
                take_text(&b.text, out);
            });
        }
        let mut out = vec![];
        take(&self.doc, &mut out);
        if let Some(comp) = &self.composition {
            take_text(&comp.prev_text, &mut out);
        }
        for entry in self.undo.iter().chain(self.redo.iter()) {
            match entry {
                HistoryEntry::Full(s) => take(&s.doc, &mut out),
                HistoryEntry::BlockText { text, .. } => take_text(text, &mut out),
                HistoryEntry::Blocks { blocks, .. } => {
                    for (_, text) in blocks {
                        take_text(text, &mut out);
                    }
                }
            }
        }
        out
    }

    pub fn break_coalescing(&mut self) {
        self.last_edit = None;
    }

    pub fn begin_group(&mut self) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if self.group.0.is_none() { self.group.0 = Some(GroupState::Empty); self.last_edit = None; }
    }

    pub fn end_group(&mut self) {
        self.group.0 = None;
        self.last_edit = None;
    }

    fn push_undo(&mut self, entry: HistoryEntry) {
        self.undo_bytes += entry.bytes();
        self.undo.push_back(entry);
        self.trim_undo();
    }

    pub fn receive_file_title(&mut self, title: &str) {
        if self.doc.title.text == title { return; }
        let clamp_title_sel = |sel: &mut Selection| {
            for pos in [&mut sel.anchor, &mut sel.head] {
                if pos.block == TITLE {
                    pos.offset = title.grapheme_indices(true).map(|(i, _)| i).chain(std::iter::once(title.len()))
                        .take_while(|i| *i <= pos.offset).last().unwrap_or(0);
                }
            }
        };
        let rename = |doc: &mut Document, sel: &mut Selection| {
            doc.title = RichText::plain(title);
            clamp_title_sel(sel);
        };
        rename(&mut self.doc, &mut self.sel);
        for s in &mut self.extra_sels {
            clamp_title_sel(s);
        }
        if let Some(comp) = &mut self.composition {
            if comp.block == TITLE {
                self.composition = None;
            } else {
                clamp_title_sel(&mut comp.prev_sel);
            }
        }
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match entry {
                HistoryEntry::Full(snapshot) => {
                    let snapshot = std::sync::Arc::make_mut(snapshot);
                    rename(&mut snapshot.doc, &mut snapshot.sel);
                    for s in &mut snapshot.extra_sels {
                        clamp_title_sel(s);
                    }
                    snapshot.bytes = doc_bytes(&snapshot.doc);
                }
                HistoryEntry::BlockText { id, text, sel, bytes } => {
                    if *id == TITLE {
                        *text = RichText::plain(title);
                        *bytes = rich_text_bytes(text);
                    }
                    clamp_title_sel(sel);
                }
                HistoryEntry::Blocks { blocks, sel, extra_sels, bytes } => {
                    for (id, text) in blocks.iter_mut() {
                        if *id == TITLE {
                            *text = RichText::plain(title);
                        }
                    }
                    clamp_title_sel(sel);
                    for s in extra_sels.iter_mut() {
                        clamp_title_sel(s);
                    }
                    *bytes = blocks_text_bytes(blocks, extra_sels);
                }
            }
        }
        self.undo_bytes = self.undo.iter().map(HistoryEntry::bytes).sum();
        self.last_edit = None;
        self.trail.clear();
        self.last_kept = None;
        self.bump_structural();
    }

    fn apply_history_entry(&mut self, entry: HistoryEntry, is_undo: bool) -> bool {
        if self.group.0.is_some() { self.group.0 = Some(GroupState::Empty); }
        match entry {
            HistoryEntry::BlockText { id, text, sel, .. } => {
                if self.text_of(id).is_some() {
                    let before = self.block_text_flags(id);
                    let old_text = std::mem::replace(self.text_mut(id).unwrap(), text);
                    let old_bytes = rich_text_bytes(&old_text);
                    let back = HistoryEntry::BlockText { id, text: old_text, sel: self.sel, bytes: old_bytes };
                    if is_undo { self.redo.push(back); } else { self.push_undo(back); }
                    self.sel = sel;
                    self.extra_sels.clear();
                    self.block_sel = None;
                    self.cell_sel = None;
                    self.last_edit = None;
                    self.dirty = true;
                    self.finish_text_edit(id, before, true);
                    self.unhide_selection();
                    self.fix_selection();
                    return true;
                }
                self.refresh_kept();
                self.bump_structural();
                self.sel = sel;
                self.extra_sels.clear();
                self.block_sel = None;
                self.cell_sel = None;
                self.last_edit = None;
                self.dirty = true;
                self.unhide_selection();
                self.fix_selection();
                true
            }
            HistoryEntry::Blocks { blocks, sel, extra_sels, .. } => {
                if blocks.iter().all(|(id, _)| self.text_of(*id).is_some()) {
                    let mut back_blocks = Vec::with_capacity(blocks.len());
                    for (id, text) in blocks {
                        let before = self.block_text_flags(id);
                        let old_text = std::mem::replace(self.text_mut(id).unwrap(), text);
                        back_blocks.push((id, old_text));
                        self.finish_text_edit(id, before, true);
                    }
                    let prev_extra = std::mem::take(&mut self.extra_sels);
                    let back_bytes = blocks_text_bytes(&back_blocks, &prev_extra);
                    let back = HistoryEntry::Blocks { blocks: back_blocks, sel: self.sel, extra_sels: prev_extra, bytes: back_bytes };
                    if is_undo { self.redo.push(back); } else { self.push_undo(back); }
                    self.sel = sel;
                    self.extra_sels = extra_sels;
                    self.block_sel = None;
                    self.cell_sel = None;
                    self.last_edit = None;
                    self.dirty = true;
                    self.unhide_selection();
                    self.fix_selection();
                    return true;
                }
                self.refresh_kept();
                self.bump_structural();
                self.sel = sel;
                self.extra_sels = extra_sels;
                self.block_sel = None;
                self.cell_sel = None;
                self.last_edit = None;
                self.dirty = true;
                self.unhide_selection();
                self.fix_selection();
                true
            }
            HistoryEntry::Full(s) => {
                self.refresh_kept();
                self.bump_structural();
                let mut doc = s.doc.clone();
                keep_outside_history(&self.doc, &mut doc);
                let prev_extra = std::mem::take(&mut self.extra_sels);
                let back = HistoryEntry::Full(std::sync::Arc::new(Snapshot::new(
                    std::mem::replace(&mut self.doc, doc),
                    self.sel,
                    prev_extra,
                )));
                if is_undo { self.redo.push(back); } else { self.push_undo(back); }
                self.sel = s.sel;
                self.extra_sels = s.extra_sels.clone();
                self.block_sel = None;
                self.cell_sel = None;
                self.last_edit = None;
                self.dirty = true;
                self.unhide_selection();
                self.fix_selection();
                true
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        self.typed_in_equation = None;
        if self.composition.is_some() {
            self.cancel_composition();
        }
        let Some(entry) = self.undo.pop_back() else { return false };
        self.undo_bytes -= entry.bytes();
        self.apply_history_entry(entry, true)
    }

    pub fn redo(&mut self) -> bool {
        self.typed_in_equation = None;
        if self.composition.is_some() {
            self.cancel_composition();
        }
        let Some(entry) = self.redo.pop() else { return false };
        self.apply_history_entry(entry, false)
    }

    fn unhide_selection(&mut self) {
        let head = self.sel.head.block;
        let anchor = self.sel.anchor.block;
        let hidden = if head != TITLE && self.is_hidden(head) {
            Some(head)
        } else if anchor != head && anchor != TITLE && self.is_hidden(anchor) {
            Some(anchor)
        } else {
            None
        };
        if let Some(hidden) = hidden {
            let us = self.units();
            let shown = |id: BlockId| us.iter().any(|u| u.id == id);
            let order = self.block_order(false);
            if let Some(i) = order.iter().position(|&id| id == hidden)
                && let Some(&to) = order[..i].iter().rev().find(|&&id| shown(id))
            {
                self.sel = Selection::caret(Pos::new(to, self.len_of(to)));
            }
        }
        if !self.extra_sels.is_empty() {
            self.normalize_extra_sels();
        }
    }

    pub fn fix_selection(&mut self) {
        if self.sel.anchor.block == self.sel.head.block
            && let Some(t) = self.text_of(self.sel.head.block)
        {
            let clamp = |off: usize| {
                let mut o = off.min(t.len());
                while !t.text.is_char_boundary(o) {
                    o -= 1;
                }
                o
            };
            self.sel = Selection {
                anchor: Pos::new(self.sel.anchor.block, clamp(self.sel.anchor.offset)),
                head: Pos::new(self.sel.head.block, clamp(self.sel.head.offset)),
            };
            if !self.extra_sels.is_empty() {
                self.normalize_extra_sels();
            }
            return;
        }
        let us = self.units();
        let fix = |core: &Core, p: Pos| -> Pos {
            match core.text_of(p.block) {
                Some(t) => {
                    let mut o = p.offset.min(t.len());
                    while !t.text.is_char_boundary(o) {
                        o -= 1;
                    }
                    Pos::new(p.block, o)
                }
                None if us.iter().any(|u| u.id == p.block) => Pos::new(p.block, 0),
                None if core.block(p.block).is_some_and(|b| !b.kind.is_container() && !matches!(b.kind, BlockKind::Table(_))) => Pos::new(p.block, 0),
                None => Pos::new(us.get(1).map(|u| u.id).unwrap_or(TITLE), 0),
            }
        };
        self.sel = Selection { anchor: fix(self, self.sel.anchor), head: fix(self, self.sel.head) };
        let scope = |id: BlockId| us.iter().find(|u| u.id == id).map(|u| u.scope);
        if self.cell_sel.is_none() && scope(self.sel.anchor.block) != scope(self.sel.head.block) {
            self.sel = Selection::caret(self.sel.head);
        }
        if !self.extra_sels.is_empty() {
            self.normalize_extra_sels();
        }
    }

    fn ensure_non_empty(&mut self) {
        if self.doc.blocks.is_empty() {
            self.doc.blocks.push(Block::text(""));
            self.invalidate_units();
        }
    }

    fn remove_lift(&mut self, id: BlockId) {
        let Some(p) = self.path(id) else { return };
        let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) else { return };
        let b = list.remove(i);
        if !b.children.is_empty() {
            list.splice(i..i, b.children);
        }
        self.invalidate_units();
    }

    fn remove_subtree(&mut self, id: BlockId) -> Option<Block> {
        let p = self.path(id)?;
        let (list, i) = container_mut(&mut self.doc.blocks, &p)?;
        let b = list.remove(i);
        self.invalidate_units();
        Some(b)
    }

    pub fn insert_after(&mut self, id: BlockId, b: Block) {
        if id == TITLE {
            self.doc.blocks.insert(0, b);
            self.invalidate_units();
            return;
        }
        let Some(p) = self.path(id) else { return };
        if let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) {
            list.insert(i + 1, b);
            self.invalidate_units();
        }
    }

    fn insert_all_after(&mut self, id: BlockId, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        if id == TITLE {
            self.doc.blocks.splice(0..0, blocks);
            self.invalidate_units();
            return;
        }
        let Some(p) = self.path(id) else { return };
        if let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) {
            list.splice(i + 1..i + 1, blocks);
            self.invalidate_units();
        }
    }

    fn insert_before(&mut self, id: BlockId, b: Block) {
        let Some(p) = self.path(id) else { return };
        if let Some((list, i)) = container_mut(&mut self.doc.blocks, &p) {
            list.insert(i, b);
            self.invalidate_units();
        }
    }

    fn normalize(&mut self) {
        fn walk(list: &mut Vec<Block>, in_cell: bool) {
            for b in list.iter_mut() {
                walk(&mut b.children, false);
                if let BlockKind::Table(t) = &mut b.kind {
                    for row in &mut t.rows {
                        for cell in row {
                            walk(&mut cell.blocks, true);
                            if cell.blocks.is_empty() && !cell.is_covered() {
                                cell.blocks.push(Block::text(""));
                            }
                        }
                    }
                }
                if matches!(b.kind, BlockKind::Grid) {
                    drop_empty_columns(&mut b.children);
                }
            }
            list.retain(|b| !(matches!(b.kind, BlockKind::Quote | BlockKind::Callout { .. }) && b.children.is_empty()));
            let mut i = 0;
            while i < list.len() {
                if matches!(list[i].kind, BlockKind::Grid) && list[i].children.len() <= 1 {
                    let g = list.remove(i);
                    let content: Vec<Block> = g.children.into_iter().flat_map(|c| c.children).collect();
                    let n = content.len();
                    list.splice(i..i, content);
                    i += n;
                } else {
                    i += 1;
                }
            }
            let _ = in_cell;
        }
        walk(&mut self.doc.blocks, false);
        self.ensure_non_empty();
        self.invalidate_units();
    }

    fn delete_selection_inner(&mut self) -> Pos {
        self.extra_sels.clear();
        let (s, e) = self.ordered();
        if s == e {
            return s;
        }
        if s.block == e.block {
            if let Some(t) = self.text_mut(s.block) {
                t.replace(s.offset..e.offset, &RichText::default());
            } else {
                return self.delete_atomic(s.block);
            }
            self.sel = Selection::caret(s);
            return s;
        }
        let us = self.units();
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        let start_unit = us[si];
        let end_unit = us[ei];
        let tail = if end_unit.text {
            self.text_of(e.block).map(|t| t.slice(e.offset..t.len())).unwrap_or_default()
        } else {
            RichText::default()
        };
        let middle: Vec<BlockId> = us[si + 1..ei].iter().map(|u| u.id).collect();
        if start_unit.text {
            let tail = if self.is_code(s.block) { RichText::plain(tail.plain_text()) } else { tail };
            if let Some(t) = self.text_mut(s.block) {
                let len = t.len();
                t.replace(s.offset..len, &tail);
            }
            for id in middle.iter().rev() {
                self.remove_lift(*id);
            }
            if e.block != TITLE {
                let kids = self.block_mut(e.block).map(|b| std::mem::take(&mut b.children)).unwrap_or_default();
                self.remove_lift(e.block);
                match self.block_mut(s.block) {
                    Some(b) if b.kind.nests() => {
                        let mut kids = kids;
                        kids.append(&mut b.children);
                        b.children = kids;
                    }
                    _ => self.insert_all_after(s.block, kids),
                }
            }
            self.normalize();
            self.sel = Selection::caret(s);
            s
        } else {
            for id in middle.iter().rev() {
                self.remove_lift(*id);
            }
            if end_unit.text {
                if let Some(t) = self.text_mut(e.block) {
                    t.replace(0..e.offset, &RichText::default());
                }
                self.remove_subtree(s.block);
                self.normalize();
                let p = Pos::new(e.block, 0);
                self.sel = Selection::caret(p);
                p
            } else {
                self.remove_subtree(e.block);
                self.delete_atomic(s.block)
            }
        }
    }

    fn delete_atomic(&mut self, id: BlockId) -> Pos {
        self.extra_sels.clear();
        let us = self.units();
        let i = self.unit_index(&us, id).unwrap_or(0);
        let p = self.path(id);
        let Some(p) = p else { return self.sel.head };
        let in_scope = us[i].scope;
        let next = us.get(i + 1).filter(|u| u.text && u.scope == in_scope).map(|u| u.id);
        let prev = us.get(i.wrapping_sub(1)).filter(|u| u.text && u.scope == in_scope && u.id != TITLE).map(|u| u.id);
        let (list, k) = container_mut(&mut self.doc.blocks, &p).unwrap();
        let pos = if let Some(n) = next.or(prev) {
            list.remove(k);
            if Some(n) == next { Pos::new(n, 0) } else { Pos::new(n, self.len_of(n)) }
        } else {
            let nb = Block::text("");
            let nid = nb.id;
            list[k] = nb;
            Pos::new(nid, 0)
        };
        self.normalize();
        self.sel = Selection::caret(pos);
        pos
    }

    pub fn delete_selection(&mut self) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if !self.extra_sels.is_empty() {
            self.multi_delete_selections();
            return;
        }
        if !self.sel.is_collapsed() {
            if self.sel.anchor.block == self.sel.head.block && self.text_of(self.sel.head.block).is_some() {
                let id = self.sel.head.block;
                let (s, e) = (self.sel.anchor.offset.min(self.sel.head.offset), self.sel.anchor.offset.max(self.sel.head.offset));
                let before = self.block_text_flags(id);
                self.checkpoint_text_block(EditKind::Other, id);
                if let Some(t) = self.text_mut(id) {
                    t.delete_range(s..e);
                }
                self.sel = Selection::caret(Pos::new(id, s));
                self.finish_text_edit(id, before, true);
                return;
            }
            let (s, e) = self.ordered();
            let ids = [s.block, e.block];
            self.hinted(&ids, Some(1), |me| {
                me.checkpoint(EditKind::Other);
                me.delete_selection_inner();
            });
        }
    }

    pub fn insert_text(&mut self, s: &str) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if !self.extra_sels.is_empty() {
            self.multi_insert_text(s);
            return;
        }
        if self.sel.anchor.block == self.sel.head.block && self.text_of(self.sel.head.block).is_some() {
            let id = self.sel.head.block;
            let (start, end) = (self.sel.anchor.offset.min(self.sel.head.offset), self.sel.anchor.offset.max(self.sel.head.offset));
            let before = self.block_text_flags(id);
            self.checkpoint_text_block(EditKind::Typing, id);
            if start < end {
                self.text_mut(id).unwrap().delete_range(start..end);
            }
            let keep_ann = self.pending_marks.as_ref().is_some_and(|m| m.annotation.is_some());
            let marks = match self.pending_marks.take() {
                Some(m) => m,
                None => self.text_of(id).map(|t| t.marks_at(start)).unwrap_or_default(),
            };
            let marks = if self.is_code(id) || id == TITLE { Marks::default() } else { marks };
            if keep_ann && marks.annotation.is_some() {
                self.pending_marks = Some(marks.clone());
            }
            if let Some(t) = self.text_mut(id) {
                t.insert_plain(start, s, marks);
            }
            self.sel = Selection::caret(Pos::new(id, start + s.len()));
            self.finish_text_edit(id, before, true);
            return;
        }
        let (sa, sb) = self.ordered();
        let hint_ids = [sa.block, sb.block];
        self.hinted(&hint_ids, Some(1), |me| {
            me.checkpoint(EditKind::Typing);
            let mut p = me.delete_selection_inner();
            if me.text_of(p.block).is_none() {
                let b = Block::text("");
                let id = b.id;
                me.insert_after(p.block, b);
                p = Pos::new(id, 0);
            }
            let keep_ann = me.pending_marks.as_ref().is_some_and(|m| m.annotation.is_some());
            let marks = match me.pending_marks.take() {
                Some(m) => m,
                None => me.text_of(p.block).map(|t| t.marks_at(p.offset)).unwrap_or_default(),
            };
            let marks = if me.is_code(p.block) || p.block == TITLE { Marks::default() } else { marks };
            if keep_ann && marks.annotation.is_some() {
                me.pending_marks = Some(marks.clone());
            }
            if let Some(t) = me.text_mut(p.block) {
                t.insert_plain(p.offset, s, marks);
            }
            me.sel = Selection::caret(Pos::new(p.block, p.offset + s.len()));
        });
    }

    pub fn replace_in_block(&mut self, id: BlockId, range: Range<usize>, s: &str) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.extra_sels.clear();
        if self.text_of(id).is_some() {
            let before = self.block_text_flags(id);
            self.checkpoint_text_block(EditKind::Typing, id);
            let (start, end, marks) = {
                let t = self.text_of(id).unwrap();
                let end = t.text.floor_char_boundary(range.end.min(t.len()));
                let start = t.text.floor_char_boundary(range.start.min(end));
                (start, end, t.marks_at(start))
            };
            let keep_ann = self.pending_marks.as_ref().is_some_and(|m| m.annotation.is_some());
            let marks = self.pending_marks.take().unwrap_or(marks);
            let marks = if self.is_code(id) || id == TITLE { Marks::default() } else { marks };
            if keep_ann && marks.annotation.is_some() {
                self.pending_marks = Some(marks.clone());
            }
            if let Some(t) = self.text_mut(id) {
                t.replace_plain(start..end, s, marks);
            }
            self.sel = Selection::caret(Pos::new(id, start + s.len()));
            self.finish_text_edit(id, before, true);
            return;
        }
        self.checkpoint(EditKind::Typing);
        self.sel = Selection::caret(Pos::new(id, range.start + s.len()));
    }

    pub fn insert_equation(&mut self, src: &str) -> Option<Pos> {
        self.insert_object(InlineKind::Equation(src.to_string()))
    }

    pub fn selection_equation_source(&self) -> Option<String> {
        let (s, e) = self.ordered();
        if s.block != e.block || s.offset >= e.offset || s.block == TITLE || self.is_code(s.block) {
            return None;
        }
        let part = self.text_of(s.block)?.slice(s.offset..e.offset);
        let src = part.plain_text();
        (!src.trim().is_empty() && part.runs.iter().all(|r| r.marks.inline.is_none())).then_some(src)
    }

    pub fn selection_to_equation(&mut self) -> Option<Pos> {
        let src = self.selection_equation_source()?;
        let (s, e) = self.ordered();
        let mut marks = self.text_of(s.block)?.slice(s.offset..e.offset).runs.first()?.marks.clone();
        marks.code = false;
        marks.link = None;
        marks.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src)));
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        self.text_mut(s.block)?.replace(s.offset..e.offset, &ins);
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(s.block, s.offset + EQUATION.len()));
        Some(s)
    }

    pub fn insert_button(&mut self, b: &InlineButton) -> Option<Pos> {
        self.insert_object(InlineKind::Button(b.clone()))
    }

    pub fn insert_reminder(&mut self, r: &InlineReminder) -> Option<Pos> {
        self.insert_object(InlineKind::Reminder(*r))
    }

    pub fn insert_doc_link(&mut self, l: &InlineDocLink) -> Option<Pos> {
        self.insert_object(InlineKind::DocLink(l.clone()))
    }

    fn insert_object(&mut self, kind: InlineKind) -> Option<Pos> {
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let p = self.delete_selection_inner();
        if self.is_code(p.block) || p.block == TITLE {
            return None;
        }
        let mut marks = self.text_of(p.block)?.marks_at(p.offset);
        marks.inline = Some(crate::docxml::to_inline(kind));
        let t = self.text_mut(p.block)?;
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        t.replace(p.offset..p.offset, &ins);
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(p.block, p.offset + EQUATION.len()));
        Some(p)
    }

    pub fn object_at(&self, p: Pos) -> Option<&Inline> {
        let t = self.text_of(p.block)?;
        let (_, m) = t.spans().find(|(r, _)| r.start <= p.offset && p.offset < r.end)?;
        m.inline.as_ref()
    }

    fn set_object(&mut self, p: Pos, kind: InlineKind) {
        let obj = crate::docxml::to_inline(kind);
        if self.object_at(p).is_none_or(|old| old.kind == obj.kind) {
            return;
        }
        let keep = self.sel;
        self.sel = Selection::caret(p);
        if matches!(obj.kind, InlineKind::Equation(_)) {
            self.checkpoint(EditKind::Equation);
        } else {
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
        }
        self.sel = keep;
        if let Some(t) = self.text_mut(p.block) {
            t.update_marks(p.offset..p.offset + EQUATION.len(), |m| m.inline = Some(obj.clone()));
        }
    }

    pub fn footnote_at(&self, p: Pos) -> Option<String> {
        self.object_at(p)?.footnote().map(str::to_string)
    }

    pub fn footnote_def(&self, id: &str) -> Option<BlockId> {
        fn find(list: &[Block], id: &str) -> Option<BlockId> {
            list.iter().find_map(|b| if crate::paste::footnote_def(&b.text.text) == Some(id) { Some(b.id) } else { find(&b.children, id) })
        }
        find(&self.doc.blocks, id)
    }

    pub fn doc_link_at(&self, p: Pos) -> Option<InlineDocLink> {
        self.object_at(p)?.doc_link().cloned()
    }

    pub fn equation_source(&self, p: Pos) -> Option<String> {
        self.object_at(p)?.equation().map(str::to_string)
    }

    pub fn set_equation_source(&mut self, p: Pos, src: &str) {
        if self.equation_source(p).is_some() {
            self.set_object(p, InlineKind::Equation(src.to_string()));
        }
    }

    pub fn equation_before_caret(&self) -> Option<(Pos, String)> {
        if !self.sel.is_collapsed() { return None; }
        let p = self.sel.head;
        if p.offset == 0 { return None; }
        let t = self.text_of(p.block)?;
        let start = prev_grapheme(&t.text, p.offset);
        if &t.text[start..p.offset] != EQUATION { return None; }
        let pos = Pos::new(p.block, start);
        let src = self.equation_source(pos)?;
        (!src.trim().is_empty()).then_some((pos, src))
    }

    pub fn button_at(&self, p: Pos) -> Option<InlineButton> {
        self.object_at(p)?.button().cloned()
    }

    pub fn set_button(&mut self, p: Pos, b: &InlineButton) {
        if self.button_at(p).is_some() {
            self.set_object(p, InlineKind::Button(b.clone()));
        }
    }

    pub fn set_props(&mut self, yaml: String) {
        if self.doc.props.as_deref().unwrap_or("") == yaml { return }
        self.checkpoint(EditKind::Other);
        self.doc.props = Some(yaml);
    }

    pub fn reminder_at(&self, p: Pos) -> Option<InlineReminder> {
        self.object_at(p)?.reminder().copied()
    }

    pub fn set_reminder(&mut self, p: Pos, r: &InlineReminder) {
        if self.reminder_at(p).is_some() {
            self.set_object(p, InlineKind::Reminder(*r));
        }
    }

    pub fn file_at(&self, p: Pos) -> Option<FileBlock> {
        self.object_at(p)?.file().cloned()
    }

    pub fn set_file_view(&mut self, id: BlockId, view: crate::model::FileView) {
        if !matches!(self.kind_of(id), Some(BlockKind::File(f)) if f.view != view) {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if let Some(BlockKind::File(f)) = self.block_mut(id).map(|b| &mut b.kind) {
            f.view = view;
        }
    }

    pub fn set_board(&mut self, id: BlockId, bd: crate::whiteboard::Board, join: bool) -> bool {
        if !matches!(self.kind_of(id), Some(BlockKind::Board(b)) if **b != bd) {
            return false;
        }
        if join {
            self.bump_structural();
            self.redo.clear();
            self.dirty = true;
        } else {
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
        }
        if let Some(b) = self.block_mut(id) {
            b.kind = BlockKind::Board(std::sync::Arc::new(bd));
        }
        true
    }

    pub fn set_table_ref(&mut self, id: BlockId, t: crate::table::TableRef) -> bool {
        if !matches!(self.kind_of(id), Some(BlockKind::DataTable(old)) if *old != t) { return false; }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        if let Some(b) = self.block_mut(id) { b.kind = BlockKind::DataTable(t); }
        true
    }

    pub fn file_to_inline(&mut self, id: BlockId) {
        let Some(BlockKind::File(f)) = self.kind_of(id).cloned() else { return };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let Some(b) = self.block_mut(id) else { return };
        let mut marks = crate::model::Marks::default();
        marks.inline = Some(crate::docxml::to_inline(InlineKind::File(f)));
        let mut t = RichText::default();
        t.push(EQUATION, marks);
        b.kind = BlockKind::Text;
        b.text = t;
        self.block_sel = None;
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(id, EQUATION.len()));
    }

    pub fn inline_to_file(&mut self, p: Pos, view: crate::model::FileView) -> Option<BlockId> {
        let mut f = self.file_at(p)?;
        f.view = view;
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let t = self.text_mut(p.block)?;
        t.replace(p.offset..p.offset + EQUATION.len(), &RichText::default());
        let b = self.block(p.block)?;
        let empty = matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty();
        let id = if empty {
            let b = self.block_mut(p.block)?;
            b.kind = BlockKind::File(f);
            b.id
        } else {
            let nb = Block::new(BlockKind::File(f), RichText::default());
            let id = nb.id;
            self.insert_after(p.block, nb);
            id
        };
        self.block_sel = None;
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(id, 0));
        Some(id)
    }

    pub fn insert_blocks(&mut self, mut blocks: Vec<Block>) -> Option<BlockId> {
        self.pasted_comments(&mut blocks);
        let mut it = blocks.into_iter();
        let first = self.insert_block(it.next()?);
        let rest: Vec<Block> = it.collect();
        let last = rest.last().map_or(first, |b| b.id);
        self.insert_all_after(first, rest);
        Some(last)
    }

    pub fn is_code(&self, id: BlockId) -> bool {
        self.block(id).is_some_and(|b| matches!(b.kind, BlockKind::Code { .. }))
    }

    pub fn kind_of(&self, id: BlockId) -> Option<&BlockKind> {
        self.block(id).map(|b| &b.kind)
    }

    pub fn enter(&mut self) {
        if !self.extra_sels.is_empty() {
            self.multi_enter();
            return;
        }
        let (sa, sb) = self.ordered();
        let fold_tail = if sa.block != TITLE { self.fold_end(sa.block) } else { TITLE };
        let hint_ids = [sa.block, sb.block, fold_tail];
        self.hinted(&hint_ids, Some(1), |me| me.enter_single());
    }

    fn enter_single(&mut self) {
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.pending_marks = None;
        let p = self.delete_selection_inner();
        if p.block == TITLE {
            let tail = self.doc.title.split_off(p.offset);
            let first = self.doc.blocks.first().map(|b| b.id);
            let first_empty = self.doc.blocks.first().is_some_and(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty());
            if tail.is_empty() && first_empty {
                self.sel = Selection::caret(Pos::new(first.unwrap(), 0));
            } else {
                let b = Block::new(BlockKind::Text, tail);
                let id = b.id;
                self.doc.blocks.insert(0, b);
                self.invalidate_units();
                self.sel = Selection::caret(Pos::new(id, 0));
            }
            return;
        }
        let Some(block) = self.block(p.block).cloned() else {
            let b = Block::text("");
            let id = b.id;
            self.insert_after(p.block, b);
            self.sel = Selection::caret(Pos::new(id, 0));
            return;
        };
        if !block.kind.has_text() {
            let b = Block::text("");
            let id = b.id;
            self.insert_after(p.block, b);
            self.sel = Selection::caret(Pos::new(id, 0));
            return;
        }
        if let BlockKind::Code { .. } = block.kind {
            let before = &block.text.text[..p.offset];
            let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
            let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let ins = format!("\n{indent}");
            self.text_mut(p.block).unwrap().insert_plain(p.offset, &ins, Marks::default());
            self.sel = Selection::caret(Pos::new(p.block, p.offset + ins.len()));
            return;
        }
        let empty = block.text.is_empty();
        if empty && block.kind.is_list() {
            if self.parent_is_text_block(p.block) {
                self.outdent_one(p.block);
            } else {
                self.block_mut(p.block).unwrap().kind = BlockKind::Text;
            }
            self.sel = Selection::caret(Pos::new(p.block, 0));
            return;
        }
        if empty && matches!(block.kind, BlockKind::Text) && block.children.is_empty() {
            if let Some(parent) = self.parent_of(p.block).cloned()
                && matches!(parent.kind, BlockKind::Quote | BlockKind::Callout { .. })
                && parent.children.last().map(|c| c.id) == Some(p.block)
                && parent.children.len() > 1
            {
                let b = self.remove_subtree(p.block).unwrap();
                self.insert_after(parent.id, b);
                self.sel = Selection::caret(Pos::new(p.block, 0));
                return;
            }
            if self.parent_is_text_block(p.block) {
                self.outdent_one(p.block);
                self.sel = Selection::caret(Pos::new(p.block, 0));
                return;
            }
        }
        let new_kind = match &block.kind {
            BlockKind::Heading { level, .. } if block.folded => BlockKind::Heading { level: *level, seq_auto: false },
            BlockKind::Heading { .. } => BlockKind::Text,
            BlockKind::Ordered { .. } => BlockKind::Ordered { seq: None },
            BlockKind::Todo { .. } => BlockKind::Todo { done: false },
            k => k.clone(),
        };
        if p.offset == 0 && !empty {
            let kind = match &block.kind {
                BlockKind::Heading { .. } => BlockKind::Text,
                _ => new_kind,
            };
            let mut nb = Block::new(kind, RichText::default());
            nb.align = block.align;
            self.insert_before(p.block, nb);
            self.sel = Selection::caret(Pos::new(p.block, 0));
            return;
        }
        let tail = self.text_mut(p.block).unwrap().split_off(p.offset);
        let mut nb = Block::new(
            if tail.is_empty() { new_kind } else { block.kind.clone().reset_for_split() },
            tail,
        );
        nb.align = block.align;
        if !nb.text.is_empty() {
            nb.bg = block.bg.clone();
        }
        let indent = matches!(nb.kind, BlockKind::Text)
            && block.text.text.starts_with(PARA_INDENT)
            && p.offset >= PARA_INDENT.len()
            && !nb.text.text.starts_with(PARA_INDENT);
        if indent {
            nb.text.insert_plain(0, PARA_INDENT, Marks::default());
        }
        let nid = nb.id;
        let has_kids = !block.children.is_empty() && !block.folded;
        if has_kids {
            self.block_mut(p.block).unwrap().children.insert(0, nb);
        } else {
            let after = self.fold_end(p.block);
            self.insert_after(after, nb);
        }
        self.sel = Selection::caret(Pos::new(nid, if indent { PARA_INDENT.len() } else { 0 }));
    }

    fn parent_is_text_block(&self, id: BlockId) -> bool {
        self.parent_of(id).is_some_and(|p| p.kind.has_text())
    }

    pub fn backspace(&mut self) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if !self.extra_sels.is_empty() {
            self.multi_backspace();
            return;
        }
        if !self.sel.is_collapsed() {
            if self.sel.anchor.block == self.sel.head.block && self.text_of(self.sel.head.block).is_some() {
                let id = self.sel.head.block;
                let (s, e) = (self.sel.anchor.offset.min(self.sel.head.offset), self.sel.anchor.offset.max(self.sel.head.offset));
                let before = self.block_text_flags(id);
                self.checkpoint_text_block(EditKind::Delete, id);
                let t = self.text_mut(id).unwrap();
                t.delete_range(s..e);
                self.sel = Selection::caret(Pos::new(id, s));
                self.finish_text_edit(id, before, true);
                return;
            }
            let (sa, sb) = self.ordered();
            let ids = [sa.block, sb.block];
            self.hinted(&ids, Some(1), |me| {
                me.checkpoint(EditKind::Delete);
                me.delete_selection_inner();
            });
            return;
        }
        let p = self.sel.head;
        if p.offset > 0 && self.text_of(p.block).is_some() {
            let start = prev_grapheme(&self.text_of(p.block).unwrap().text, p.offset);
            if self.equation_source(Pos::new(p.block, start)).is_some() {
                self.sel = Selection { anchor: p, head: Pos::new(p.block, start) };
                self.pending_marks = None;
                self.break_coalescing();
                return;
            }
            let before = self.block_text_flags(p.block);
            self.checkpoint_text_block(EditKind::Delete, p.block);
            let t = self.text_mut(p.block).unwrap();
            t.delete_range(start..p.offset);
            self.sel = Selection::caret(Pos::new(p.block, start));
            self.finish_text_edit(p.block, before, true);
            return;
        }
        if p.block == TITLE {
            return;
        }
        let us = self.units();
        let mut hint_ids = vec![p.block];
        if let Some(i) = self.unit_index(&us, p.block) {
            if i > 0 { hint_ids.push(us[i - 1].id); }
            if let Some(n) = us.get(i + 1) { hint_ids.push(n.id); }
        }
        self.hinted(&hint_ids, Some(1), |me| me.backspace_structural(p));
    }

    fn backspace_structural(&mut self, p: Pos) {
        let Some(block) = self.block(p.block).cloned() else {
            self.checkpoint(EditKind::Other);
            self.delete_atomic(p.block);
            return;
        };
        if !block.kind.has_text() {
            self.checkpoint(EditKind::Other);
            self.delete_atomic(p.block);
            return;
        }
        if !self.backspace_to_title && matches!(block.kind, BlockKind::Text) && !self.parent_is_text_block(p.block) && !self.first_in_quote(p.block) {
            let us = self.units();
            if let Some(i) = self.unit_index(&us, p.block)
                && i > 0
                && us[i - 1].id == TITLE
                && us[i].scope.is_none()
            {
                if block.text.is_empty()
                    && block.children.is_empty()
                    && let Some(next) = us.get(i + 1).filter(|u| u.text && u.scope == us[i].scope && u.id != TITLE)
                {
                    let next = next.id;
                    self.checkpoint(EditKind::Other);
                    self.break_coalescing();
                    self.remove_subtree(p.block);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(next, 0));
                }
                return;
            }
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        match block.kind {
            BlockKind::Text => {}
            BlockKind::Code { .. } => {
                if block.text.is_empty() {
                    self.block_mut(p.block).unwrap().kind = BlockKind::Text;
                }
                return;
            }
            _ => {
                let b = self.block_mut(p.block).unwrap();
                b.kind = BlockKind::Text;
                return;
            }
        }
        if self.parent_is_text_block(p.block) {
            self.outdent_one(p.block);
            return;
        }
        if self.first_in_quote(p.block) {
            let parent = self.parent_of(p.block).unwrap().id;
            let b = self.remove_subtree(p.block).unwrap();
            self.insert_before(parent, b);
            self.normalize();
            return;
        }
        self.merge_into_previous(p.block);
    }

    fn first_in_quote(&self, id: BlockId) -> bool {
        self.parent_of(id).is_some_and(|q| matches!(q.kind, BlockKind::Quote | BlockKind::Callout { .. }) && q.children.first().map(|c| c.id) == Some(id))
    }

    fn merge_into_previous(&mut self, id: BlockId) {
        let us = self.units();
        let Some(i) = self.unit_index(&us, id) else { return };
        if i == 0 {
            return;
        }
        let cur = us[i];
        let prev = us[i - 1];
        if let Some(mut p) = self.path(id)
            && let Some(&Seg::Cell(r, c, 0)) = p.last()
        {
            if self.len_of(id) == 0 && self.block(id).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text)) {
                let table = self.table_scope_at(&p);
                *p.last_mut().unwrap() = Seg::Cell(r, c, 1);
                match block_at(&self.doc.blocks, &p).map(|b| (b.id, b.kind.has_text())) {
                    Some((next, true)) => {
                        self.remove_subtree(id);
                        self.normalize();
                        self.sel = Selection::caret(Pos::new(next, 0));
                    }
                    Some(_) => {}
                    None => {
                        if let Some(t) = table {
                            self.select_block(t);
                        }
                    }
                }
            }
            return;
        }
        if prev.scope != cur.scope {
            if let Some(t) = self.enclosing_table_in(prev.id, cur.scope) {
                if self.len_of(id) == 0 && self.block(id).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text)) {
                    self.remove_subtree(id);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(prev.id, self.len_of(prev.id)));
                } else {
                    self.sel = Selection::caret(Pos::new(id, 0));
                }
                self.select_block(t);
            }
            return;
        }
        if !prev.text {
            if self.len_of(id) == 0 && self.block(id).is_some_and(|b| b.children.is_empty()) {
                self.remove_subtree(id);
                self.normalize();
                self.sel = Selection::caret(Pos::new(prev.id, 0));
            } else {
                self.remove_subtree(prev.id);
                self.normalize();
                self.sel = Selection::caret(Pos::new(id, 0));
            }
            return;
        }
        if self.is_code(prev.id) {
            if self.len_of(id) == 0 && self.block(id).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text)) {
                self.remove_subtree(id);
                self.normalize();
            }
            self.sel = Selection::caret(Pos::new(prev.id, self.len_of(prev.id)));
            return;
        }
        let text = self.text_of(id).cloned().unwrap_or_default();
        let kids = self.block_mut(id).map(|b| std::mem::take(&mut b.children)).unwrap_or_default();
        let at = self.len_of(prev.id);
        self.text_mut(prev.id).unwrap().append(&text);
        self.remove_subtree(id);
        match self.block_mut(prev.id) {
            Some(pb) if pb.kind.nests() => pb.children.extend(kids),
            _ => self.insert_all_after(prev.id, kids),
        }
        self.normalize();
        self.sel = Selection::caret(Pos::new(prev.id, at));
    }

    pub fn delete_forward(&mut self) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if !self.extra_sels.is_empty() {
            self.multi_delete_forward();
            return;
        }
        if !self.sel.is_collapsed() {
            if self.sel.anchor.block == self.sel.head.block && self.text_of(self.sel.head.block).is_some() {
                let id = self.sel.head.block;
                let (s, e) = (self.sel.anchor.offset.min(self.sel.head.offset), self.sel.anchor.offset.max(self.sel.head.offset));
                let before = self.block_text_flags(id);
                self.checkpoint_text_block(EditKind::Delete, id);
                let t = self.text_mut(id).unwrap();
                t.delete_range(s..e);
                self.sel = Selection::caret(Pos::new(id, s));
                self.finish_text_edit(id, before, true);
                return;
            }
            let (sa, sb) = self.ordered();
            let ids = [sa.block, sb.block];
            self.hinted(&ids, Some(1), |me| {
                me.checkpoint(EditKind::Delete);
                me.delete_selection_inner();
            });
            return;
        }
        let p = self.sel.head;
        let Some(len) = self.text_of(p.block).map(|t| t.len()) else {
            self.hinted(&[p.block], Some(1), |me| {
                me.checkpoint(EditKind::Other);
                me.delete_atomic(p.block);
            });
            return;
        };
        if p.offset < len {
            let before = self.block_text_flags(p.block);
            self.checkpoint_text_block(EditKind::Delete, p.block);
            let t = self.text_mut(p.block).unwrap();
            let end = next_grapheme(&t.text, p.offset);
            t.delete_range(p.offset..end);
            self.finish_text_edit(p.block, before, true);
            return;
        }
        let us = self.units();
        let Some(i) = self.unit_index(&us, p.block) else { return };
        let Some(next) = us.get(i + 1).copied() else { return };
        let hint_ids = [p.block, next.id];
        self.hinted(&hint_ids, Some(1), |me| me.delete_forward_structural(p, len, us, i, next));
    }

    fn delete_forward_structural(&mut self, p: Pos, len: usize, us: Vec<Unit>, i: usize, next: Unit) {
        if next.scope != us[i].scope {
            if let Some(t) = self.enclosing_table_in(next.id, us[i].scope) {
                self.checkpoint(EditKind::Other);
                if p.block != TITLE
                    && len == 0
                    && self.block(p.block).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
                {
                    self.remove_subtree(p.block);
                    self.normalize();
                    self.sel = Selection::caret(Pos::new(next.id, 0));
                }
                self.select_block(t);
            }
            return;
        }
        if self.path(next.id).is_some_and(|q| matches!(q.last(), Some(Seg::Cell(_, _, 0)))) {
            return;
        }
        if !next.text {
            self.checkpoint(EditKind::Other);
            if p.block != TITLE
                && len == 0
                && self.block(p.block).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
            {
                self.remove_subtree(p.block);
                self.normalize();
                self.sel = Selection::caret(Pos::new(next.id, 0));
            } else {
                self.remove_subtree(next.id);
                self.normalize();
                self.sel = Selection::caret(p);
            }
            return;
        }
        if self.is_code(next.id) {
            if p.block != TITLE
                && len == 0
                && self.block(p.block).is_some_and(|b| b.children.is_empty() && matches!(b.kind, BlockKind::Text))
            {
                self.checkpoint(EditKind::Other);
                self.remove_subtree(p.block);
                self.normalize();
                self.sel = Selection::caret(Pos::new(next.id, 0));
            }
            return;
        }
        if self.is_code(p.block) {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.merge_into_previous(next.id);
        self.sel = Selection::caret(p);
    }

    pub fn delete_to_start(&mut self) {
        let p = self.sel.head;
        if self.sel.is_collapsed() && p.offset > 0 {
            self.sel.anchor = Pos::new(p.block, 0);
        }
        for s in &mut self.extra_sels {
            let ep = s.head;
            if s.is_collapsed() && ep.offset > 0 {
                s.anchor = Pos::new(ep.block, 0);
            }
        }
        self.backspace();
    }

    pub fn delete_word_back(&mut self) {
        let p = self.sel.head;
        if self.sel.is_collapsed()
            && p.offset > 0
            && let Some(t) = self.text_of(p.block)
        {
            self.sel.anchor = Pos::new(p.block, prev_word(&t.text, p.offset));
        }
        let updates: Vec<(usize, usize)> = self
            .extra_sels
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                (s.is_collapsed() && s.head.offset > 0)
                    .then(|| self.text_of(s.head.block).map(|t| (i, prev_word(&t.text, s.head.offset))))
                    .flatten()
            })
            .collect();
        for (i, off) in updates {
            let b = self.extra_sels[i].head.block;
            self.extra_sels[i].anchor = Pos::new(b, off);
        }
        self.backspace();
    }

    pub fn selected_blocks(&self) -> Vec<BlockId> {
        if self.block_sel.is_some() {
            return self.block_sel_ids();
        }
        if self.cell_sel.is_some() {
            return self.cell_blocks();
        }
        let us = self.units();
        let (s, e) = self.ordered_in(&us);
        let si = self.unit_index(&us, s.block).unwrap_or(0);
        let ei = self.unit_index(&us, e.block).unwrap_or(0);
        let ids: Vec<BlockId> = us[si..=ei].iter().map(|u| u.id).filter(|id| *id != TITLE).collect();
        self.topmost_in(&ids, &path_index(&self.doc.blocks))
    }

    pub fn indent(&mut self) {
        let ids = self.selected_blocks();
        if ids.is_empty() {
            return;
        }
        self.hinted(&ids, Some(1), |me| {
            me.checkpoint(EditKind::Other);
            for &id in &ids {
                me.indent_one(id);
            }
            me.fix_selection();
        });
    }

    pub fn can_indent(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let i = seg_index(*p.last().unwrap());
        if i == 0 {
            return false;
        }
        let mut prev_path = p.clone();
        *prev_path.last_mut().unwrap() = with_index(*p.last().unwrap(), i - 1);
        let Some(prev) = block_at(&self.doc.blocks, &prev_path) else { return false };
        let can_parent = prev.kind.nests();
        let me = block_at(&self.doc.blocks, &p).unwrap();
        can_parent && !matches!(me.kind, BlockKind::Column { .. }) && nest_depth(&p) < MAX_NEST_DEPTH
    }

    pub fn can_outdent(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(pp) = parent_path(&p) else { return false };
        let Some(parent) = block_at(&self.doc.blocks, pp) else { return false };
        parent.kind.has_text() && !matches!(p.last(), Some(Seg::Cell(..)))
    }

    fn indent_one(&mut self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let i = seg_index(*p.last().unwrap());
        if i == 0 {
            return false;
        }
        let mut prev_path = p.clone();
        *prev_path.last_mut().unwrap() = with_index(*p.last().unwrap(), i - 1);
        let Some(prev) = block_at(&self.doc.blocks, &prev_path) else { return false };
        let can_parent = matches!(
            prev.kind,
            BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
        );
        let me = block_at(&self.doc.blocks, &p).unwrap();
        if !can_parent || matches!(me.kind, BlockKind::Column { .. }) || nest_depth(&p) >= MAX_NEST_DEPTH {
            return false;
        }
        let b = self.remove_subtree(id).unwrap();
        let prev = block_at_mut(&mut self.doc.blocks, &prev_path).unwrap();
        prev.children.push(b);
        true
    }

    pub fn outdent(&mut self) {
        let ids = self.selected_blocks();
        if ids.is_empty() {
            return;
        }
        self.hinted(&ids, Some(1), |me| {
            me.checkpoint(EditKind::Other);
            for &id in ids.iter().rev() {
                me.outdent_one(id);
            }
            me.fix_selection();
        });
    }

    fn outdent_one(&mut self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        let Some(pp) = parent_path(&p) else { return false };
        let Some(parent) = block_at(&self.doc.blocks, pp) else { return false };
        if !parent.kind.has_text() || matches!(p.last(), Some(Seg::Cell(..))) {
            return false;
        }
        let parent_id = parent.id;
        let i = seg_index(*p.last().unwrap());
        let pb = block_at_mut(&mut self.doc.blocks, pp).unwrap();
        let mut b = pb.children.remove(i);
        let following: Vec<Block> = pb.children.drain(i..).collect();
        let id = b.id;
        if b.kind.nests() {
            b.children.extend(following);
            self.insert_after(parent_id, b);
        } else {
            self.insert_after(parent_id, b);
            self.insert_all_after(id, following);
        }
        true
    }

    pub fn para_indent_scope(&self, id: BlockId) -> bool {
        if id == TITLE || !matches!(self.kind_of(id), Some(BlockKind::Text)) || self.is_in_table(id) {
            return false;
        }
        let Some(p) = self.path(id) else { return false };
        (1..p.len()).all(|n| {
            block_at(&self.doc.blocks, &p[..n]).is_some_and(|b| {
                !matches!(b.kind, BlockKind::Quote | BlockKind::Callout { .. }) && !b.kind.is_list()
            })
        })
    }

    pub fn para_indent_count(&self) -> usize {
        let mut n = 0;
        self.doc.for_each_block(|b| {
            if matches!(b.kind, BlockKind::Text) && !b.text.text.is_empty() && self.para_indent_scope(b.id) {
                n += 1;
            }
        });
        n
    }

    pub fn indent_all_paragraphs(&mut self) -> usize {
        let mut ids = vec![];
        self.doc.for_each_block(|b| {
            if matches!(b.kind, BlockKind::Text) && !b.text.text.is_empty() && self.para_indent_scope(b.id) {
                ids.push(b.id);
            }
        });
        let todo: Vec<BlockId> = ids
            .into_iter()
            .filter(|id| self.text_of(*id).is_some_and(|t| !t.text.starts_with(PARA_INDENT)))
            .collect();
        if todo.is_empty() {
            return 0;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        for id in &todo {
            let Some(marks) = self.text_of(*id).map(|t| t.marks_at(0)) else { continue };
            if let Some(text) = self.text_mut(*id) {
                text.insert_plain(0, PARA_INDENT, marks);
            }
        }
        for p in [&mut self.sel.anchor, &mut self.sel.head] {
            if todo.contains(&p.block) && p.offset > 0 {
                p.offset += PARA_INDENT.len();
            }
        }
        if !self.extra_sels.is_empty() {
            for s in &mut self.extra_sels {
                for p in [&mut s.anchor, &mut s.head] {
                    if todo.contains(&p.block) && p.offset > 0 {
                        p.offset += PARA_INDENT.len();
                    }
                }
            }
            self.normalize_extra_sels();
        }
        todo.len()
    }

    pub fn ordered_number_options(&self, id: BlockId) -> Option<(u32, Option<u32>)> {
        let path = self.path(id)?;
        let (list, i) = siblings_at(&self.doc.blocks, &path)?;
        if !matches!(list[i].kind, BlockKind::Ordered { .. }) { return None }
        let previous = (0..i).rev().find(|j| matches!(list[*j].kind, BlockKind::Ordered { .. }));
        Some((ordered_number(list, i), previous.map(|j| ordered_number(list, j).saturating_add(1))))
    }

    pub fn set_ordered_number(&mut self, id: BlockId, value: u32, continue_previous: bool) {
        if value == 0 || self.ordered_number_options(id).is_none() { return }
        let seq = if continue_previous {
            let Some(path) = self.path(id) else { return };
            let Some((list, i)) = siblings_at(&self.doc.blocks, &path) else { return };
            if i > 0 && matches!(list[i - 1].kind, BlockKind::Ordered { .. }) { None } else { Some(value) }
        } else { Some(value) };
        self.checkpoint(EditKind::Other);
        if let Some(b) = self.block_mut(id) { b.kind = BlockKind::Ordered { seq }; }
        self.break_coalescing();
    }

    pub fn turn_into(&mut self, ids: &[BlockId], kind: BlockKind) {
        let ids: Vec<BlockId> = ids.iter().copied().filter(|id| *id != TITLE).collect();
        if ids.is_empty() {
            return;
        }
        self.hinted(&ids, Some(1), |me| {
            me.checkpoint(EditKind::Other);
            me.break_coalescing();
            if matches!(kind, BlockKind::Quote | BlockKind::Callout { .. }) {
                me.wrap_blocks(&ids, kind);
            } else {
                for id in &ids {
                    me.turn_one(*id, kind.clone());
                }
            }
            me.normalize();
            me.fix_selection();
        });
    }

    pub fn toggle_turn_into(&mut self, ids: &[BlockId], kind: BlockKind) {
        let same = |k: &BlockKind| match (k, &kind) {
            (BlockKind::Heading { level: a, .. }, BlockKind::Heading { level: b, .. }) => a == b,
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        };
        let already = !ids.is_empty()
            && ids.iter().all(|id| match kind {
                BlockKind::Quote => self.parent_of(*id).is_some_and(|p| matches!(p.kind, BlockKind::Quote)),
                _ => self.kind_of(*id).is_some_and(same),
            });
        if !already {
            self.turn_into(ids, kind);
        } else if matches!(kind, BlockKind::Quote) {
            self.checkpoint(EditKind::Other);
            for id in ids {
                self.lift_out_of_container(*id);
            }
            self.normalize();
            self.fix_selection();
        } else {
            self.turn_into(ids, BlockKind::Text);
        }
    }

    pub fn unwrap_container(&mut self, children: &[BlockId]) {
        self.checkpoint(EditKind::Other);
        for c in children {
            self.lift_out_of_container(*c);
        }
        self.normalize();
        self.fix_selection();
    }

    fn wrap_blocks(&mut self, ids: &[BlockId], kind: BlockKind) {
        let disc = std::mem::discriminant(&kind);
        let ids: Vec<BlockId> = ids
            .iter()
            .copied()
            .filter(|id| !self.parent_of(*id).is_some_and(|p| std::mem::discriminant(&p.kind) == disc))
            .filter(|id| !(disc == std::mem::discriminant(&BlockKind::Quote) && self.kind_of(*id).is_some_and(|k| matches!(k, BlockKind::Quote | BlockKind::Table(_)))))
            .collect();
        let mut groups: Vec<Vec<BlockId>> = vec![];
        let mut last: Option<Path> = None;
        for id in ids {
            let Some(p) = self.path(id) else { continue };
            let adjacent = last.as_ref().is_some_and(|l| {
                l.len() == p.len()
                    && l[..l.len() - 1] == p[..p.len() - 1]
                    && with_index(*l.last().unwrap(), seg_index(*l.last().unwrap()) + 1) == *p.last().unwrap()
            });
            if adjacent {
                groups.last_mut().unwrap().push(id);
            } else {
                groups.push(vec![id]);
            }
            last = Some(p);
        }
        for g in groups {
            let p = self.path(g[0]).unwrap();
            let (list, i) = container_mut(&mut self.doc.blocks, &p).unwrap();
            let inner: Vec<Block> = list.drain(i..i + g.len()).collect();
            list.insert(i, Block::new(kind.clone(), RichText::default()).with_children(inner));
        }
    }

    fn lift_out_of_container(&mut self, id: BlockId) {
        let Some(parent) = self.parent_of(id).cloned() else { return };
        if !matches!(parent.kind, BlockKind::Quote | BlockKind::Callout { .. }) {
            return;
        }
        let i = parent.children.iter().position(|c| c.id == id).unwrap();
        let pp = self.path(parent.id).unwrap();
        let (list, k) = container_mut(&mut self.doc.blocks, &pp).unwrap();
        let mut before = list.remove(k);
        let kind = before.kind.clone();
        let mut after_kids = before.children.split_off(i);
        let me = after_kids.remove(0);
        let mut at = k;
        if !before.children.is_empty() {
            list.insert(at, before);
            at += 1;
        }
        list.insert(at, me);
        if !after_kids.is_empty() {
            let mut rest = Block::new(kind, RichText::default());
            rest.children = after_kids;
            list.insert(at + 1, rest);
        }
    }

    fn turn_one(&mut self, id: BlockId, kind: BlockKind) {
        if id == TITLE {
            return;
        }
        match kind {
            BlockKind::Quote | BlockKind::Callout { .. } => {
                if self.parent_of(id).is_some_and(|p| std::mem::discriminant(&p.kind) == std::mem::discriminant(&kind)) {
                    return;
                }
                let Some(p) = self.path(id) else { return };
                let (list, i) = container_mut(&mut self.doc.blocks, &p).unwrap();
                let inner = list.remove(i);
                let wrapper = Block::new(kind, RichText::default()).with_children(vec![inner]);
                list.insert(i, wrapper);
            }
            k => {
                let Some(b) = self.block_mut(id) else { return };
                if !b.kind.has_text() {
                    return;
                }
                let anchors = crate::comments::ids_on(b);
                let to_code = matches!(k, BlockKind::Code { .. }) && !matches!(b.kind, BlockKind::Code { .. });
                if let BlockKind::Code { .. } = k {
                    b.text = RichText::plain(b.text.plain_text());
                }
                if matches!(b.kind, BlockKind::Heading { .. }) != matches!(k, BlockKind::Heading { .. })
                    || matches!(b.kind, BlockKind::Code { .. }) != matches!(k, BlockKind::Code { .. })
                {
                    b.folded = false;
                }
                b.kind = k;
                if to_code || !b.comments.is_empty() { crate::comments::refit(b, &anchors) }
                if !b.kind.nests() {
                    let kids = std::mem::take(&mut b.children);
                    self.insert_all_after(id, kids);
                }
            }
        }
    }

    pub fn set_align(&mut self, ids: &[BlockId], align: Align) {
        self.hinted(ids, None, |me| {
            me.checkpoint(EditKind::Other);
            for id in ids {
                if let Some(b) = me.block_mut(*id) {
                    b.align = align;
                }
            }
        });
    }

    pub fn set_block_bg(&mut self, ids: &[BlockId], bg: Option<ColorName>) {
        self.hinted(ids, None, |me| {
            me.checkpoint(EditKind::Other);
            for id in ids {
                if let Some(b) = me.block_mut(*id)
                    && b.kind.takes_bg()
                {
                    b.bg = bg.clone();
                }
            }
        });
    }

    pub fn toggle_todo(&mut self, id: BlockId) {
        self.hinted(&[id], None, |me| {
            me.checkpoint(EditKind::Other);
            if let Some(b) = me.block_mut(id)
                && let BlockKind::Todo { done } = &mut b.kind
            {
                *done = !*done;
            }
        });
    }

    pub fn can_fold(&self, id: BlockId) -> bool {
        let Some(p) = self.path(id) else { return false };
        if p.iter().any(|s| matches!(s, Seg::Cell(..)))
            || (1..p.len()).any(|k| block_at(&self.doc.blocks, &p[..k]).is_some_and(|a| matches!(a.kind, BlockKind::Callout { .. })))
        {
            return false;
        }
        let Some(b) = block_at(&self.doc.blocks, &p) else { return false };
        match b.kind {
            BlockKind::Heading { .. } => true,
            BlockKind::Text => !b.children.is_empty(),
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => !b.children.is_empty() || b.folded,
            _ => false,
        }
    }

    pub fn toggle_fold(&mut self, id: BlockId) {
        self.hinted(&[id], None, |me| {
            me.bump_structural();
            me.dirty = true;
            if let Some(b) = me.block_mut(id) {
                b.folded = !b.folded;
            }
            me.fix_selection_after_fold(id);
        });
    }

    pub fn set_code_folded(&mut self, id: BlockId, folded: bool) -> bool {
        if !self.block(id).is_some_and(|b| matches!(b.kind, BlockKind::Code { .. }) && b.folded != folded) { return false; }
        if self.composition.is_some() {
            self.finish_composition();
        }
        let Some(b) = self.block_mut(id) else { return false };
        b.folded = folded;
        self.dirty = true;
        if folded {
            self.extra_sels.retain(|s| s.head.block != id && s.anchor.block != id);
        }
        if folded && self.block_sel.is_none() && (self.sel.head.block == id || self.sel.anchor.block == id) {
            self.select_block(id);
        }
        true
    }

    pub fn fold_end(&self, id: BlockId) -> BlockId {
        let Some(b) = self.block(id) else { return id };
        let BlockKind::Heading { level, .. } = b.kind else { return id };
        if !b.folded {
            return id;
        }
        let Some(p) = self.path(id) else { return id };
        let Some((list, i)) = siblings_at(&self.doc.blocks, &p) else { return id };
        list[i + 1..]
            .iter()
            .take_while(|s| !matches!(s.kind, BlockKind::Heading { level: l, .. } if l <= level))
            .last()
            .map(|s| s.id)
            .unwrap_or(id)
    }

    pub fn unfold_to(&mut self, id: BlockId) {
        self.bump_structural();
        fn go(list: &mut [Block], id: BlockId, changed: &mut bool) {
            let Some(i) = list.iter().position(|b| find_path(std::slice::from_ref(b), id).is_some()) else { return };
            loop {
                let mut hider: Option<(u8, usize)> = None;
                for (j, b) in list[..i].iter().enumerate() {
                    if let BlockKind::Heading { level, .. } = b.kind {
                        if hider.is_some_and(|(l, _)| level <= l) {
                            hider = None;
                        }
                        if hider.is_none() && b.folded {
                            hider = Some((level, j));
                        }
                    }
                }
                if let (Some((l, _)), BlockKind::Heading { level, .. }) = (hider, &list[i].kind)
                    && *level <= l
                {
                    hider = None;
                }
                match hider {
                    Some((_, j)) => {
                        list[j].folded = false;
                        *changed = true;
                    }
                    None => break,
                }
            }
            if list[i].id != id {
                let b = &mut list[i];
                *changed |= b.folded;
                b.folded = false;
                go(&mut b.children, id, changed);
                if let BlockKind::Table(t) = &mut b.kind {
                    t.rows.iter_mut().flatten().for_each(|cell| go(&mut cell.blocks, id, changed));
                }
            }
        }
        let mut changed = false;
        go(&mut self.doc.blocks, id, &mut changed);
        self.dirty |= changed;
    }

    pub fn is_hidden(&self, id: BlockId) -> bool {
        if id == TITLE {
            return false;
        }
        self.with_path(id, |p| {
            for n in 1..=p.len() {
                let Some((list, i)) = siblings_at(&self.doc.blocks, &p[..n]) else { return false };
                if n < p.len() && list[i].folded {
                    return true;
                }
                let mut stop = match list[i].kind {
                    BlockKind::Heading { level, .. } => level,
                    _ => u8::MAX,
                };
                if stop <= 1 {
                    continue;
                }
                for b in list[..i].iter().rev() {
                    if let BlockKind::Heading { level, .. } = b.kind
                        && level < stop
                    {
                        if b.folded {
                            return true;
                        }
                        stop = level;
                        if stop <= 1 {
                            break;
                        }
                    }
                }
            }
            false
        }).unwrap_or(false)
    }

    pub fn reveal_caret(&mut self) {
        let (a, b) = match self.block_sel {
            Some(bs) => (bs.anchor, bs.head),
            None => (self.sel.anchor.block, self.sel.head.block),
        };
        if a != TITLE && self.is_hidden(a) {
            self.unfold_to(a);
        }
        if b != a && b != TITLE && self.is_hidden(b) {
            self.unfold_to(b);
        }
    }

    fn fix_selection_after_fold(&mut self, id: BlockId) {
        let us = self.units();
        if let Some(bs) = self.block_sel {
            let shown = self.block_order(true);
            if !shown.contains(&bs.anchor) || !shown.contains(&bs.head) {
                self.block_sel = None;
                self.sel = Selection::caret(Pos::new(id, self.len_of(id)));
            }
        }
        if !us.iter().any(|u| u.id == self.sel.head.block) || !us.iter().any(|u| u.id == self.sel.anchor.block) {
            self.sel = Selection::caret(Pos::new(id, self.len_of(id)));
            self.fix_selection();
        } else if !self.extra_sels.is_empty() {
            self.normalize_extra_sels();
        }
    }

    pub fn insert_block(&mut self, b: Block) -> BlockId {
        self.checkpoint(EditKind::Other);
        self.extra_sels.clear();
        let id = b.id;
        let at = self.sel.head.block;
        let replace = at != TITLE
            && self.block(at).is_some_and(|x| matches!(x.kind, BlockKind::Text) && x.text.is_empty() && x.children.is_empty());
        if replace {
            let p = self.path(at).unwrap();
            let (list, i) = container_mut(&mut self.doc.blocks, &p).unwrap();
            list[i] = b;
        } else {
            self.insert_after(at, b);
        }
        id
    }

    pub fn ensure_paragraph_after(&mut self, id: BlockId) -> BlockId {
        let us = self.units();
        let i = self.unit_index(&us, id);
        if let Some(i) = i
            && let Some(n) = us.get(i + 1)
            && n.text
            && n.scope == us[i].scope
            && self.cell_of(n.id) == self.cell_of(id)
        {
            return n.id;
        }
        let b = Block::text("");
        let nid = b.id;
        self.insert_after(id, b);
        nid
    }

    pub fn insert_paragraph_after(&mut self, id: BlockId) -> BlockId {
        self.checkpoint(EditKind::Other);
        self.extra_sels.clear();
        let b = Block::text("");
        let nid = b.id;
        self.insert_after(id, b);
        nid
    }

    pub fn delete_block(&mut self, id: BlockId) {
        self.checkpoint(EditKind::Other);
        self.extra_sels.clear();
        let us = self.units();
        let i = self.unit_index(&us, id).unwrap_or(0);
        self.remove_subtree(id);
        self.normalize();
        let us2 = self.units();
        let target = us2.get(i.min(us2.len() - 1).max(1)).or(us2.last()).map(|u| u.id).unwrap_or(TITLE);
        self.sel = Selection::caret(Pos::new(target, 0));
    }

    pub fn move_block(&mut self, id: BlockId, target: BlockId, after: bool) {
        if id == target {
            return;
        }
        if let (Some(p), Some(t)) = (self.path(id), self.path(target))
            && t.starts_with(&p)
        {
            return;
        }
        self.hinted(&[id, target], Some(1), |me| {
            me.checkpoint(EditKind::Other);
            let Some(b) = me.remove_subtree(id) else { return };
            if after { me.insert_after(target, b) } else { me.insert_before(target, b) }
            me.normalize();
            me.fix_selection();
        });
    }

    pub fn move_blocks(&mut self, ids: &[BlockId], target: BlockId, place: DropPlace) -> bool {
        let Some(tp) = self.path(target) else { return false };
        if ids.iter().any(|id| self.path(*id).is_none_or(|p| tp.starts_with(&p))) {
            return false;
        }
        if place == DropPlace::FirstChild && !self.holds_dropped(target) {
            return false;
        }
        let before = self.doc.blocks.clone();
        let blocks: Vec<Block> = ids.iter().filter_map(|id| self.remove_subtree(*id)).collect();
        let first = blocks.first().map(|b| b.id);
        match place {
            DropPlace::Before => blocks.into_iter().for_each(|b| self.insert_before(target, b)),
            DropPlace::After => self.insert_all_after(target, blocks),
            DropPlace::FirstChild => {
                if let Some(t) = self.block_mut(target) {
                    t.children.splice(0..0, blocks);
                }
            }
        }
        if self.doc.blocks == before || first.is_none() {
            self.doc.blocks = before;
            return false;
        }
        let after = std::mem::replace(&mut self.doc.blocks, before);
        self.checkpoint(EditKind::Other);
        self.doc.blocks = after;
        self.normalize();
        self.fix_selection();
        let us = self.units();
        let scope = |id| us.iter().find(|u| u.id == id).map(|u| u.scope);
        if scope(self.sel.anchor.block) != scope(self.sel.head.block) {
            self.sel = Selection::caret(self.sel.head);
        }
        true
    }

    fn holds_dropped(&self, id: BlockId) -> bool {
        self.kind_of(id).is_some_and(|k| k.nests() || matches!(k, BlockKind::Quote | BlockKind::Callout { .. } | BlockKind::Column { .. }))
    }

    pub fn can_move_image_beside(&self, image: BlockId, target: BlockId) -> bool {
        image != target && matches!(self.kind_of(image), Some(BlockKind::Image { .. })) && self.takes_images_beside(target)
    }

    pub fn takes_images_beside(&self, target: BlockId) -> bool {
        if !matches!(self.kind_of(target), Some(BlockKind::Image { .. })) { return false; }
        match self.parent_of(target) {
            None => true,
            Some(col) if matches!(col.kind, BlockKind::Column { .. }) => self.parent_of(col.id)
                .is_some_and(|grid| matches!(grid.kind, BlockKind::Grid) && grid.children.len() < crate::model::MAX_IMAGE_ROW_COLS),
            _ => false,
        }
    }

    pub fn move_image_beside(&mut self, image: BlockId, target: BlockId, before: bool) -> bool {
        if !self.can_move_image_beside(image, target) { return false; }
        self.checkpoint(EditKind::Other);
        self.place_image_beside(image, target, before);
        self.normalize();
        self.clear_block_sel();
        self.cell_sel = None;
        self.sel = Selection::caret(Pos::new(image, 0));
        self.fix_selection();
        true
    }

    pub fn insert_images_beside(&mut self, blocks: Vec<Block>, target: BlockId, before: bool) -> bool {
        if blocks.is_empty() || !blocks.iter().all(|b| matches!(b.kind, BlockKind::Image { .. })) { return false; }
        let Some(first) = blocks.first().map(|b| b.id) else { return false };
        if !self.takes_images_beside(target) { return false; }
        self.checkpoint(EditKind::Other);
        let ids: Vec<BlockId> = blocks.iter().map(|b| b.id).collect();
        self.insert_all_after(target, blocks);
        let mut anchor = target;
        for (i, &id) in ids.iter().enumerate() {
            let side = i == 0 && before;
            if !self.can_move_image_beside(id, anchor) { break; }
            self.place_image_beside(id, anchor, side);
            anchor = id;
        }
        self.normalize();
        self.clear_block_sel();
        self.cell_sel = None;
        self.sel = Selection::caret(Pos::new(*ids.last().unwrap_or(&first), 0));
        self.fix_selection();
        true
    }

    pub fn in_columns(&self, id: BlockId) -> bool {
        let mut at = id;
        while let Some(p) = self.parent_of(at) {
            if matches!(p.kind, BlockKind::Column { .. }) { return true }
            at = p.id;
        }
        false
    }

    pub fn section_ids(&self, id: BlockId) -> Vec<BlockId> {
        let Some(&BlockKind::Heading { level, .. }) = self.kind_of(id) else { return vec![] };
        if self.is_in_table(id) { return vec![id]; }
        let list: &[Block] = match self.parent_of(id) { None => &self.doc.blocks, Some(b) => &b.children };
        let Some(i) = list.iter().position(|b| b.id == id) else { return vec![] };
        let mut out = vec![id];
        for b in &list[i + 1..] {
            if matches!(b.kind, BlockKind::Heading { level: l, .. } if l <= level) { break; }
            out.push(b.id);
        }
        out
    }

    pub fn move_section(&mut self, id: BlockId, target: BlockId, place: SectionPlace) -> bool {
        let ids = self.section_ids(id);
        let (Some(&BlockKind::Heading { level, .. }), Some(&BlockKind::Heading { level: tl, .. })) = (self.kind_of(id), self.kind_of(target)) else { return false };
        let Some(tp) = self.path(target) else { return false };
        if ids.iter().any(|m| self.path(*m).is_some_and(|p| tp.starts_with(&p))) { return false; }
        let to = match place { SectionPlace::Inside => (tl + 1).min(9), _ => tl };
        let delta = to as i32 - level as i32;
        let anchor = match place {
            SectionPlace::Before => None,
            _ => self.section_ids(target).into_iter().rev().find(|t| !ids.contains(t)),
        };
        let before = self.doc.blocks.clone();
        let mut blocks: Vec<Block> = ids.iter().filter_map(|i| self.remove_subtree(*i)).collect();
        fn shift(list: &mut [Block], delta: i32) {
            for b in list {
                if let BlockKind::Heading { level, .. } = &mut b.kind { *level = (*level as i32 + delta).clamp(1, 9) as u8; }
                shift(&mut b.children, delta);
            }
        }
        shift(&mut blocks, delta);
        match anchor {
            None => blocks.into_iter().for_each(|b| self.insert_before(target, b)),
            Some(a) => self.insert_all_after(a, blocks),
        }
        if self.doc.blocks == before {
            self.doc.blocks = before;
            return false;
        }
        let after = std::mem::replace(&mut self.doc.blocks, before);
        self.checkpoint(EditKind::Other);
        self.doc.blocks = after;
        self.normalize();
        self.clear_block_sel();
        self.fix_selection();
        true
    }

    pub fn can_move_beside(&self, ids: &[BlockId], target: BlockId) -> bool {
        let Some(tp) = self.path(target) else { return false };
        if ids.is_empty() || matches!(self.kind_of(target), None | Some(BlockKind::Grid | BlockKind::Column { .. })) { return false; }
        if ids.iter().any(|id| matches!(self.kind_of(*id), None | Some(BlockKind::Grid | BlockKind::Column { .. }))
            || self.path(*id).is_none_or(|p| tp.starts_with(&p))) { return false; }
        match self.parent_of(target) {
            None => true,
            Some(col) if matches!(col.kind, BlockKind::Column { .. }) => self.parent_of(col.id).is_some_and(|grid| {
                let emptied = grid.children.iter().filter(|c| c.children.iter().all(|b| ids.contains(&b.id))).count();
                matches!(grid.kind, BlockKind::Grid) && grid.children.len() - emptied < MAX_COLUMNS
            }),
            _ => false,
        }
    }

    pub fn move_beside(&mut self, ids: &[BlockId], target: BlockId, before: bool) -> bool {
        if !self.can_move_beside(ids, target) { return false; }
        self.checkpoint(EditKind::Other);
        let blocks: Vec<Block> = ids.iter().filter_map(|id| self.remove_subtree(*id)).collect();
        self.place_beside(blocks, target, before);
        self.normalize();
        self.clear_block_sel();
        self.cell_sel = None;
        if let Some(&first) = ids.first() {
            self.sel = Selection::caret(Pos::new(first, 0));
        }
        self.fix_selection();
        true
    }

    fn place_image_beside(&mut self, image: BlockId, target: BlockId, before: bool) {
        let moved = self.remove_subtree(image).unwrap();
        self.place_beside(vec![moved], target, before);
    }

    fn place_beside(&mut self, blocks: Vec<Block>, target: BlockId, before: bool) {
        let column = self.parent_of(target).filter(|c| matches!(c.kind, BlockKind::Column { .. })).map(|b| b.id);
        let grid = column.and_then(|col| self.parent_of(col).map(|b| b.id));
        let new_column = Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default()).with_children(blocks);
        if let (Some(grid), Some(column)) = (grid, column) {
            let g = self.block_mut(grid).unwrap();
            let at = g.children.iter().position(|c| c.id == column).unwrap() + usize::from(!before);
            let ratio = 1. / (g.children.len() as f32 + 1.);
            for col in &mut g.children {
                if let BlockKind::Column { ratio: r } = &mut col.kind { *r *= 1. - ratio; }
            }
            let mut new_column = new_column;
            new_column.kind = BlockKind::Column { ratio };
            g.children.insert(at, new_column);
        } else {
            let grid = Block::new(BlockKind::Grid, RichText::default());
            let slot = self.block_mut(target).unwrap();
            let original = std::mem::replace(slot, grid);
            let old_column = Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default()).with_children(vec![original]);
            slot.children = if before { vec![new_column, old_column] } else { vec![old_column, new_column] };
        }
    }

    pub fn replace_document(&mut self, doc: Document) {
        self.checkpoint(EditKind::Other);
        self.doc.title = doc.title;
        self.doc.cover = doc.cover;
        self.doc.blocks = doc.blocks;
        if self.doc.blocks.is_empty() { self.doc.blocks.push(Block::text("")); }
        self.normalize();
        self.clear_block_sel();
        self.extra_sels.clear();
        self.cell_sel = None;
        self.sel = Selection::caret(Pos::new(TITLE, 0));
        self.fix_selection();
    }

    pub fn insert_blocks_at(&mut self, mut blocks: Vec<Block>, target: BlockId, place: DropPlace) {
        if blocks.is_empty() || self.path(target).is_none() {
            return;
        }
        self.pasted_comments(&mut blocks);
        let place = if place == DropPlace::FirstChild && !self.holds_dropped(target) { DropPlace::After } else { place };
        self.checkpoint(EditKind::Other);
        self.extra_sels.clear();
        match place {
            DropPlace::Before => blocks.into_iter().for_each(|b| self.insert_before(target, b)),
            DropPlace::After => self.insert_all_after(target, blocks),
            DropPlace::FirstChild => {
                if let Some(t) = self.block_mut(target) {
                    t.children.splice(0..0, blocks);
                }
            }
        }
        self.normalize();
    }

    pub fn replace_empty_or_insert_at(&mut self, mut blocks: Vec<Block>, target: BlockId, place: DropPlace) {
        if blocks.is_empty() || self.path(target).is_none() {
            return;
        }
        let empty = place == DropPlace::After
            && self.block(target).is_some_and(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty());
        if !empty {
            return self.insert_blocks_at(blocks, target, place);
        }
        self.pasted_comments(&mut blocks);
        self.checkpoint(EditKind::Other);
        self.extra_sels.clear();
        self.insert_all_after(target, blocks);
        self.remove_subtree(target);
        self.normalize();
    }

    pub fn column_ratios(&self, grid: BlockId) -> Vec<f32> {
        self.block(grid)
            .map(|g| g.children.iter().map(|c| if let BlockKind::Column { ratio } = c.kind { ratio } else { 0. }).collect())
            .unwrap_or_default()
    }

    pub fn add_column(&mut self, grid: BlockId, at: usize) -> Option<BlockId> {
        let n = self.block(grid)?.children.len();
        if n >= MAX_COLUMNS {
            return None;
        }
        self.checkpoint(EditKind::Other);
        let g = self.block_mut(grid)?;
        for c in g.children.iter_mut().filter(|c| c.children.is_empty()) {
            c.children.push(Block::text(""));
        }
        let m = 1. / (n as f32 + 1.);
        let ratio = |b: &Block| if let BlockKind::Column { ratio } = b.kind { ratio } else { 0. };
        let eligible = |r: f32| r * (1. - m) > MIN_COLUMN_RATIO;
        let o: f32 = g.children.iter().map(ratio).filter(|&r| eligible(r)).sum();
        let i = if m < o { m / o } else { 0. };
        for c in g.children.iter_mut() {
            if let BlockKind::Column { ratio } = &mut c.kind
                && eligible(*ratio)
            {
                *ratio *= 1. - i;
            }
        }
        let text = Block::text("");
        let tid = text.id;
        let col = Block::new(BlockKind::Column { ratio: m }, RichText::default()).with_children(vec![text]);
        g.children.insert(at.min(n), col);
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(tid, 0));
        Some(tid)
    }

    pub fn set_column_ratios(&mut self, grid: BlockId, ratios: &[f32]) {
        if self.column_ratios(grid) == ratios {
            return;
        }
        self.checkpoint(EditKind::Other);
        if let Some(g) = self.block_mut(grid) {
            for (c, &r) in g.children.iter_mut().zip(ratios) {
                if let BlockKind::Column { ratio } = &mut c.kind {
                    *ratio = r;
                }
            }
        }
    }

    pub fn focus_column_end(&mut self, col: BlockId) {
        let Some(c) = self.block(col) else { return };
        let reuse = c.children.last().filter(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty()).map(|b| b.id);
        let id = match reuse {
            Some(id) => id,
            None => {
                self.checkpoint(EditKind::Other);
                let b = Block::text("");
                let id = b.id;
                if let Some(c) = self.block_mut(col) {
                    c.children.push(b);
                }
                id
            }
        };
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(id, 0));
    }

    pub fn text_blocks_in(&self, ids: &[BlockId]) -> Vec<BlockId> {
        let mut out = vec![];
        let mut seen = HashSet::default();
        for &id in ids {
            if let Some(b) = self.block(id) {
                let mut sub = vec![];
                super::table_ops::text_blocks(std::slice::from_ref(b), &mut sub);
                for tid in sub {
                    if tid != TITLE && seen.insert(tid) {
                        out.push(tid);
                    }
                }
            }
        }
        out
    }

    fn selected_text_ranges(&self) -> Vec<(BlockId, Range<usize>)> {
        if !self.extra_sels.is_empty() && !self.in_block_mode() && self.cell_sel.is_none() {
            let mut out = Vec::with_capacity(self.extra_sels.len() + 1);
            for sel in self.all_selections() {
                if sel.anchor.block != sel.head.block {
                    continue;
                }
                let id = sel.head.block;
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                if lo >= hi || id == TITLE || self.is_hidden(id) {
                    continue;
                }
                let Some(b) = self.block(id) else { continue };
                if !b.kind.has_text() || matches!(b.kind, BlockKind::Code { .. }) {
                    continue;
                }
                out.push((id, lo..hi));
            }
            return out;
        }
        if self.sel.anchor.block == self.sel.head.block {
            let id = self.sel.head.block;
            let (lo, hi) = if self.sel.anchor.offset <= self.sel.head.offset {
                (self.sel.anchor.offset, self.sel.head.offset)
            } else {
                (self.sel.head.offset, self.sel.anchor.offset)
            };
            if lo >= hi || id == TITLE {
                return vec![];
            }
            let Some(b) = self.block(id) else { return vec![] };
            if !b.kind.has_text() || matches!(b.kind, BlockKind::Code { .. }) || self.is_hidden(id) {
                return vec![];
            }
            return vec![(id, lo..hi)];
        }
        let us = self.units();
        let (Some(ai), Some(hi)) = (self.unit_index(&us, self.sel.anchor.block), self.unit_index(&us, self.sel.head.block)) else {
            return vec![];
        };
        let (si, ei, s, e) = if ai <= hi { (ai, hi, self.sel.anchor, self.sel.head) } else { (hi, ai, self.sel.head, self.sel.anchor) };
        let mut out = Vec::with_capacity(ei - si + 1);
        for (idx, u) in us[si..=ei].iter().enumerate() {
            if !u.text || u.id == TITLE {
                continue;
            }
            let Some(b) = self.block(u.id) else { continue };
            if matches!(b.kind, BlockKind::Code { .. }) {
                continue;
            }
            let i = si + idx;
            let a = if i == si { s.offset } else { 0 };
            let end = if i == ei { e.offset } else { b.text.len() };
            if a < end {
                out.push((u.id, a..end));
            }
        }
        out
    }

    pub fn mark_active(&self, get: fn(&Marks) -> bool) -> bool {
        if self.cell_sel.is_some() || self.in_block_mode() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            let mut any = false;
            for id in ids {
                if id == TITLE || self.is_code(id) {
                    continue;
                }
                let Some(t) = self.text_of(id).filter(|t| !t.is_empty()) else { continue };
                any = true;
                if !t.all_marks(0..t.len(), get) {
                    return false;
                }
            }
            return any;
        }
        if !self.extra_sels.is_empty() {
            let targets = self.selected_text_ranges();
            return !targets.is_empty()
                && targets.iter().all(|(id, r)| self.text_of(*id).is_some_and(|t| t.all_marks(r.clone(), get)));
        }
        if self.sel.anchor.block == self.sel.head.block {
            let id = self.sel.head.block;
            let (lo, hi) = if self.sel.anchor.offset <= self.sel.head.offset {
                (self.sel.anchor.offset, self.sel.head.offset)
            } else {
                (self.sel.head.offset, self.sel.anchor.offset)
            };
            if lo >= hi || id == TITLE {
                return false;
            }
            let Some(b) = self.block(id) else { return false };
            if !b.kind.has_text() || matches!(b.kind, BlockKind::Code { .. }) || self.is_hidden(id) {
                return false;
            }
            return b.text.all_marks(lo..hi, get);
        }
        let us = self.units();
        let (Some(ai), Some(hi)) = (self.unit_index(&us, self.sel.anchor.block), self.unit_index(&us, self.sel.head.block)) else {
            return false;
        };
        let (si, ei, s, e) = if ai <= hi { (ai, hi, self.sel.anchor, self.sel.head) } else { (hi, ai, self.sel.head, self.sel.anchor) };
        let mut any = false;
        for (idx, u) in us[si..=ei].iter().enumerate() {
            if !u.text || u.id == TITLE {
                continue;
            }
            let Some(b) = self.block(u.id) else { continue };
            if matches!(b.kind, BlockKind::Code { .. }) {
                continue;
            }
            let i = si + idx;
            let a = if i == si { s.offset } else { 0 };
            let end = if i == ei { e.offset } else { b.text.len() };
            if a >= end {
                continue;
            }
            any = true;
            if !b.text.all_marks(a..end, get) {
                return false;
            }
        }
        any
    }

    pub fn toggle_mark(&mut self, get: fn(&Marks) -> bool, set: fn(&mut Marks, bool)) {
        if self.cell_sel.is_some() || self.in_block_mode() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            let targets: Vec<BlockId> = ids
                .into_iter()
                .filter(|&id| id != TITLE && !self.is_code(id) && self.text_of(id).is_some_and(|t| !t.is_empty()))
                .collect();
            if targets.is_empty() {
                return;
            }
            let all = targets.iter().all(|&id| self.text_of(id).is_some_and(|t| t.all_marks(0..t.len(), get)));
            if let [id] = targets.as_slice() {
                let id = *id;
                self.checkpoint_text_block(EditKind::Other, id);
                let before = self.block_text_flags(id);
                if let Some(t) = self.text_mut(id) {
                    let len = t.len();
                    t.update_marks(0..len, |m| set(m, !all));
                }
                self.finish_text_edit(id, before, true);
                return;
            }
            self.checkpoint(EditKind::Other);
            for id in targets {
                if let Some(t) = self.text_mut(id) {
                    let len = t.len();
                    t.update_marks(0..len, |m| set(m, !all));
                }
            }
            return;
        }
        if self.sel.is_collapsed() && self.extra_sels.is_empty() {
            let p = self.sel.head;
            let mut m = self.pending_marks.clone().unwrap_or_else(|| self.text_of(p.block).map(|t| t.marks_at(p.offset)).unwrap_or_default());
            let v = get(&m);
            set(&mut m, !v);
            self.pending_marks = Some(m);
            return;
        }
        let targets = self.selected_text_ranges();
        if targets.is_empty() {
            return;
        }
        let all = targets.iter().all(|(id, r)| self.text_of(*id).unwrap().all_marks(r.clone(), get));
        if targets.len() == 1 && self.extra_sels.is_empty() {
            let (id, r) = targets.into_iter().next().unwrap();
            self.checkpoint_text_block(EditKind::Other, id);
            let before = self.block_text_flags(id);
            self.text_mut(id).unwrap().update_marks(r, |m| set(m, !all));
            self.finish_text_edit(id, before, true);
            return;
        }
        self.checkpoint(EditKind::Other);
        for (id, r) in targets {
            self.text_mut(id).unwrap().update_marks(r, |m| set(m, !all));
        }
    }

    pub fn apply_marks(&mut self, f: impl Fn(&mut Marks) + Copy) {
        let targets = self.selected_text_ranges();
        if targets.is_empty() {
            return;
        }
        if targets.len() == 1 && self.extra_sels.is_empty() {
            let (id, r) = targets.into_iter().next().unwrap();
            self.checkpoint_text_block(EditKind::Other, id);
            let before = self.block_text_flags(id);
            self.text_mut(id).unwrap().update_marks(r, f);
            self.finish_text_edit(id, before, true);
            return;
        }
        self.checkpoint(EditKind::Other);
        for (id, r) in targets {
            self.text_mut(id).unwrap().update_marks(r, f);
        }
    }

    pub fn apply_marks_to_blocks(&mut self, ids: &[BlockId], f: impl Fn(&mut Marks) + Copy) {
        let targets: Vec<BlockId> = self
            .text_blocks_in(ids)
            .into_iter()
            .filter(|&id| !self.is_code(id) && self.text_of(id).is_some_and(|t| !t.is_empty()))
            .collect();
        if targets.is_empty() {
            return;
        }
        if let [id] = targets.as_slice() {
            let id = *id;
            self.checkpoint_text_block(EditKind::Other, id);
            let before = self.block_text_flags(id);
            if let Some(t) = self.text_mut(id) {
                let len = t.len();
                t.update_marks(0..len, f);
            }
            self.finish_text_edit(id, before, true);
            return;
        }
        self.checkpoint(EditKind::Other);
        for id in targets {
            if let Some(t) = self.text_mut(id) {
                let len = t.len();
                t.update_marks(0..len, f);
            }
        }
    }

    pub fn annotation_span_at(&self, pos: Pos) -> Option<(Range<usize>, Annotation)> {
        if pos.block == TITLE || self.is_code(pos.block) { return None }
        let t = self.text_of(pos.block)?;
        let mut target: Option<(Range<usize>, Annotation)> = None;
        for (r, m) in t.spans() {
            let Some(a) = &m.annotation else { continue };
            let hits = if pos.offset == 0 { r.start == 0 && !r.is_empty() } else { r.start < pos.offset && pos.offset <= r.end };
            if hits {
                target = Some((r, a.clone()));
                break;
            }
        }
        let (mut range, ann) = target?;
        for (r, m) in t.spans() {
            if m.annotation.as_ref() == Some(&ann) {
                if r.end == range.start { range.start = r.start; }
                else if r.start == range.end { range.end = r.end; }
            }
        }
        for (r, m) in t.spans().collect::<Vec<_>>().into_iter().rev() {
            if m.annotation.as_ref() == Some(&ann) && r.end == range.start {
                range.start = r.start;
            }
        }
        Some((range, ann))
    }

    pub fn annotation_at_selection(&self) -> Option<Annotation> {
        if self.cell_sel.is_some() || self.in_block_mode() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            let mut found: Option<Annotation> = None;
            for id in ids {
                if id == TITLE || self.is_code(id) { continue }
                let Some(t) = self.text_of(id).filter(|t| !t.is_empty()) else { continue };
                for (_, m) in t.spans() {
                    match (&found, &m.annotation) {
                        (None, Some(a)) => found = Some(a.clone()),
                        (Some(prev), Some(a)) if prev == a => {}
                        _ => return None,
                    }
                }
            }
            return found;
        }
        if self.sel.is_collapsed() {
            if let Some(m) = &self.pending_marks {
                return m.annotation.clone();
            }
            return self.annotation_span_at(self.sel.head).map(|(_, a)| a);
        }
        let targets = self.selected_text_ranges();
        let mut found: Option<Annotation> = None;
        for (id, range) in targets {
            let Some(t) = self.text_of(id) else { continue };
            for (r, m) in t.spans() {
                if r.start < range.end && r.end > range.start {
                    match (&found, &m.annotation) {
                        (None, Some(a)) => found = Some(a.clone()),
                        (Some(prev), Some(a)) if prev == a => {}
                        _ => return None,
                    }
                }
            }
        }
        found
    }

    pub fn set_annotation(&mut self, ann: Option<Annotation>) {
        if self.cell_sel.is_some() || self.in_block_mode() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            let targets: Vec<BlockId> = ids
                .into_iter()
                .filter(|&id| id != TITLE && !self.is_code(id) && self.text_of(id).is_some_and(|t| !t.is_empty()))
                .collect();
            if targets.is_empty() { return }
            if let [id] = targets.as_slice() {
                let id = *id;
                self.checkpoint_text_block(EditKind::Other, id);
                let before = self.block_text_flags(id);
                if let Some(t) = self.text_mut(id) {
                    let len = t.len();
                    t.update_marks(0..len, |m| m.annotation = ann.clone());
                }
                self.finish_text_edit(id, before, true);
                return;
            }
            self.checkpoint(EditKind::Other);
            for id in targets {
                if let Some(t) = self.text_mut(id) {
                    let len = t.len();
                    t.update_marks(0..len, |m| m.annotation = ann.clone());
                }
            }
            return;
        }
        if self.sel.is_collapsed() && self.extra_sels.is_empty() {
            let p = self.sel.head;
            if let Some(m) = &mut self.pending_marks {
                m.annotation = ann;
                return;
            }
            if let Some((range, _)) = self.annotation_span_at(p) {
                self.set_annotation_in_range(p.block, range, ann);
                return;
            }
            let mut m = self.text_of(p.block).map(|t| t.marks_at(p.offset)).unwrap_or_default();
            m.annotation = ann;
            self.pending_marks = Some(m);
            return;
        }
        let targets = self.selected_text_ranges();
        if targets.is_empty() { return }
        if targets.len() == 1 && self.extra_sels.is_empty() {
            let (id, r) = targets.into_iter().next().unwrap();
            self.checkpoint_text_block(EditKind::Other, id);
            let before = self.block_text_flags(id);
            self.text_mut(id).unwrap().update_marks(r, |m| m.annotation = ann.clone());
            self.finish_text_edit(id, before, true);
            return;
        }
        self.checkpoint(EditKind::Other);
        for (id, r) in targets {
            self.text_mut(id).unwrap().update_marks(r, |m| m.annotation = ann.clone());
        }
    }

    pub fn set_annotation_in_range(&mut self, block: BlockId, range: Range<usize>, ann: Option<Annotation>) {
        if block == TITLE || self.is_code(block) || range.is_empty() { return }
        if self.text_of(block).is_none() { return }
        self.checkpoint_text_block(EditKind::Other, block);
        let before = self.block_text_flags(block);
        if let Some(t) = self.text_mut(block) {
            t.update_marks(range, |m| m.annotation = ann.clone());
        }
        self.finish_text_edit(block, before, true);
    }

    pub fn toggle_annotation(&mut self, ann: Annotation) {
        if self.annotation_at_selection().as_ref() == Some(&ann) {
            self.clear_annotation();
        } else {
            self.set_annotation(Some(ann));
        }
    }

    pub fn clear_annotation(&mut self) {
        self.set_annotation(None);
    }

    pub fn comment_targets(&self) -> Vec<(BlockId, Option<Range<usize>>)> {
        let mut out = vec![];
        let blocks = if self.block_sel.is_some() { self.block_sel_ids() } else if self.cell_sel.is_some() { self.cell_blocks() } else { vec![] };
        if !blocks.is_empty() {
            fn walk(b: &Block, out: &mut Vec<(BlockId, Option<Range<usize>>)>) {
                if crate::comments::whole_block(&b.kind) { out.push((b.id, None)); return }
                if crate::comments::marks_text(&b.kind) && !b.text.is_empty() { out.push((b.id, Some(0..b.text.len()))) }
                b.children.iter().for_each(|c| walk(c, out));
            }
            for id in blocks { if let Some(b) = self.block(id) { walk(b, &mut out) } }
            return out;
        }
        if self.sel.anchor.block == self.sel.head.block {
            let id = self.sel.head.block;
            if id != TITLE
                && let Some(b) = self.block(id)
                && b.kind.has_text()
                && !self.is_hidden(id)
            {
                let (lo, hi) = if self.sel.anchor.offset <= self.sel.head.offset {
                    (self.sel.anchor.offset, self.sel.head.offset)
                } else {
                    (self.sel.head.offset, self.sel.anchor.offset)
                };
                if matches!(b.kind, BlockKind::Code { .. }) {
                    out.push((id, None));
                } else if lo < hi {
                    out.push((id, Some(lo..hi)));
                }
            }
            return out;
        }
        let us = self.units();
        let (Some(ai), Some(hi)) = (self.unit_index(&us, self.sel.anchor.block), self.unit_index(&us, self.sel.head.block)) else {
            return out;
        };
        let (si, ei, s, e) = if ai <= hi { (ai, hi, self.sel.anchor, self.sel.head) } else { (hi, ai, self.sel.head, self.sel.anchor) };
        for (idx, u) in us[si..=ei].iter().enumerate() {
            if !u.text || u.id == TITLE { continue }
            let Some(b) = self.block(u.id) else { continue };
            let i = si + idx;
            let a = if i == si { s.offset } else { 0 };
            let end = if i == ei { e.offset } else { b.text.len() };
            if matches!(b.kind, BlockKind::Code { .. }) {
                out.push((u.id, None));
            } else if a < end {
                out.push((u.id, Some(a..end)));
            }
        }
        out
    }

    pub fn add_comment(&mut self, author: &str, text: RichText) -> Option<String> {
        let targets = self.comment_targets();
        if targets.is_empty() { return None }
        let quote: Vec<String> = targets.iter().filter_map(|(id, r)| {
            let b = self.block(*id)?;
            Some(match r { Some(r) => b.text.slice(r.clone()).plain_text(), None => crate::comments::block_label(b) })
        }).collect();
        let thread = crate::comments::Thread::new(quote.join("\n"), false, author, text);
        let id = thread.id.clone();
        let anchors: Vec<(BlockId, Option<Range<usize>>, String)> = targets.iter().filter_map(|(b, r)| {
            let block = self.block(*b)?;
            Some((*b, r.clone(), r.as_ref().map(|r| block.text.text[r.clone()].to_string()).unwrap_or_default()))
        }).collect();
        mark_comment(&mut self.doc, &id, &anchors);
        if let Some(comp) = &mut self.composition {
            for (ab, r, words) in &anchors {
                if *ab == comp.block && let Some(r) = r {
                    mark_comment_text(&mut comp.prev_text, &id, r, words);
                }
            }
        }
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match entry {
                HistoryEntry::Full(snapshot) => mark_comment(&mut std::sync::Arc::make_mut(snapshot).doc, &id, &anchors),
                HistoryEntry::BlockText { id: bid, text, .. } => {
                    for (ab, r, words) in &anchors {
                        if *ab == *bid && let Some(r) = r {
                            mark_comment_text(text, &id, r, words);
                        }
                    }
                }
                HistoryEntry::Blocks { blocks, .. } => {
                    for (bid, text) in blocks.iter_mut() {
                        for (ab, r, words) in &anchors {
                            if *ab == *bid && let Some(r) = r {
                                mark_comment_text(text, &id, r, words);
                            }
                        }
                    }
                }
            }
        }
        self.doc.comments.push(thread);
        self.comments_changed();
        Some(id)
    }

    pub fn add_page_comment(&mut self, author: &str, text: RichText) -> String {
        let t = crate::comments::Thread::new(String::new(), true, author, text);
        let id = t.id.clone();
        self.doc.comments.push(t);
        self.comments_changed();
        id
    }

    fn thread_mut(&mut self, id: &str) -> Option<&mut crate::comments::Thread> { self.doc.comments.iter_mut().find(|t| t.id == id) }

    pub fn reply_comment(&mut self, id: &str, author: &str, text: RichText) -> Option<String> {
        let r = crate::comments::Reply::new(author, text);
        let rid = r.id.clone();
        self.thread_mut(id)?.replies.push(r);
        self.comments_changed();
        Some(rid)
    }

    pub fn edit_reply(&mut self, id: &str, reply: &str, text: RichText) -> bool {
        let Some(r) = self.thread_mut(id).and_then(|t| t.replies.iter_mut().find(|r| r.id == reply)) else { return false };
        if r.text == text { return true }
        r.text = text;
        r.edited = Some(crate::time::now_ms().max(r.at));
        self.comments_changed();
        true
    }

    pub fn delete_reply(&mut self, id: &str, reply: &str) -> bool {
        let Some(t) = self.doc.comments.iter().find(|t| t.id == id) else { return false };
        match t.replies.iter().position(|r| r.id == reply) {
            None => false,
            Some(0) => self.delete_comment(id),
            Some(_) if t.replies.len() == 1 => self.delete_comment(id),
            Some(i) => {
                if let Some(t) = self.thread_mut(id) { t.replies.remove(i); }
                self.comments_changed();
                true
            }
        }
    }

    pub fn react_comment(&mut self, id: &str, reply: &str, who: &str, emoji: &str) -> bool {
        if !crate::comments::valid_reaction(emoji) { return false }
        let Some(r) = self.thread_mut(id).and_then(|t| t.replies.iter_mut().find(|r| r.id == reply)) else { return false };
        r.toggle_reaction(who, emoji);
        self.comments_changed();
        true
    }

    pub fn solve_comment(&mut self, id: &str, by: Option<&str>) -> bool {
        let Some(t) = self.thread_mut(id) else { return false };
        let solved = by.map(|by| crate::comments::Solved { by: by.to_string(), at: crate::time::now_ms() });
        if t.solved.is_some() == solved.is_some() { return true }
        t.solved = solved;
        self.comments_changed();
        true
    }

    pub fn delete_comment(&mut self, id: &str) -> bool {
        let Some(i) = self.doc.comments.iter().position(|t| t.id == id) else { return false };
        self.doc.comments.remove(i);
        crate::comments::strip(&mut self.doc, |x| x == id);
        if let Some(m) = &mut self.pending_marks { m.comments.retain(|x| x != id); }
        if let Some(comp) = &mut self.composition {
            strip_comment_text(&mut comp.prev_text, id);
        }
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match entry {
                HistoryEntry::Full(snapshot) => {
                    let snapshot = std::sync::Arc::make_mut(snapshot);
                    crate::comments::strip(&mut snapshot.doc, |x| x == id);
                }
                HistoryEntry::BlockText { text, .. } => strip_comment_text(text, id),
                HistoryEntry::Blocks { blocks, .. } => {
                    for (_, text) in blocks.iter_mut() {
                        strip_comment_text(text, id);
                    }
                }
            }
        }
        self.comments_changed();
        true
    }

    pub fn comment_snapshot(&self, id: &str) -> Option<RemovedComment> {
        let at = self.doc.comments.iter().position(|t| t.id == id)?;
        let history = self.undo.iter().chain(self.redo.iter()).map(|entry| match entry {
            HistoryEntry::Full(s) => comment_anchors(&s.doc, id),
            HistoryEntry::BlockText { id: bid, text, .. } => comment_text_anchors(*bid, text, id),
            HistoryEntry::Blocks { blocks, .. } => blocks
                .iter()
                .flat_map(|(bid, text)| comment_text_anchors(*bid, text, id))
                .collect(),
        }).collect();
        Some(RemovedComment { thread: self.doc.comments[at].clone(), at, anchors: comment_anchors(&self.doc, id), history, depth: (self.undo.len(), self.redo.len()) })
    }

    pub fn restore_comment(&mut self, r: RemovedComment) -> bool {
        let RemovedComment { thread, at, anchors, history, depth } = r;
        if let Some(t) = self.thread_mut(&thread.id) {
            *t = thread;
        } else {
            let id = thread.id.clone();
            mark_comment(&mut self.doc, &id, &anchors);
            let comp_can_mark = self.composition.as_ref().is_some_and(|c| c.block != TITLE && self.block(c.block).is_some_and(|b| crate::comments::marks_text(&b.kind)));
            if comp_can_mark
                && let Some(comp) = &mut self.composition
            {
                for (ab, r, words) in &anchors {
                    if *ab == comp.block && let Some(r) = r {
                        mark_comment_text(&mut comp.prev_text, &id, r, words);
                    }
                }
            }
            let same = depth == (self.undo.len(), self.redo.len());
            for (i, entry) in self.undo.iter_mut().chain(self.redo.iter_mut()).enumerate() {
                let a = if same { &history[i] } else { &anchors };
                match entry {
                    HistoryEntry::Full(snapshot) => mark_comment(&mut std::sync::Arc::make_mut(snapshot).doc, &id, a),
                    HistoryEntry::BlockText { id: bid, text, .. } => {
                        for (ab, r, words) in a {
                            if *ab == *bid && let Some(r) = r {
                                mark_comment_text(text, &id, r, words);
                            }
                        }
                    }
                    HistoryEntry::Blocks { blocks, .. } => {
                        for (bid, text) in blocks.iter_mut() {
                            for (ab, r, words) in a {
                                if *ab == *bid && let Some(r) = r {
                                    mark_comment_text(text, &id, r, words);
                                }
                            }
                        }
                    }
                }
            }
            let at = at.min(self.doc.comments.len());
            self.doc.comments.insert(at, thread);
        }
        self.comments_changed();
        true
    }

    fn comments_changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.display_gen = self.display_gen.wrapping_add(1);
        self.comment_gen = self.comment_gen.wrapping_add(1);
        self.dirty_text_log.clear();
        self.dirty_text_base = self.display_gen;
        self.dirty = true;
        self.last_edit = None;
    }

    pub fn pasted_comments(&self, blocks: &mut [Block]) {
        let known: std::collections::HashSet<&str> = self.doc.comments.iter().map(|t| t.id.as_str()).collect();
        let here = crate::comments::anchored(&self.doc);
        crate::comments::strip_blocks(blocks, &|id: &str| !known.contains(id) || here.contains(id));
    }

    pub fn in_block_mode(&self) -> bool {
        self.block_sel.is_some()
    }

    pub fn clear_block_sel(&mut self) {
        self.block_sel = None;
    }

    pub fn select_block(&mut self, id: BlockId) {
        if id == TITLE || self.block(id).is_none() {
            return;
        }
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.block_sel = Some(BlockSel { anchor: id, head: id });
        self.extra_sels.clear();
        self.cell_sel = None;
    }

    pub fn menu_targets(&mut self, id: BlockId) -> Vec<BlockId> {
        let ids = self.block_sel_ids();
        if ids.contains(&id) {
            return ids;
        }
        self.select_block(id);
        vec![id]
    }

    pub fn select_blocks(&mut self, anchor: BlockId, head: BlockId) {
        if [anchor, head].iter().any(|&id| id == TITLE || self.block(id).is_none()) {
            return;
        }
        self.select_range(anchor, head);
    }

    pub(crate) fn select_range(&mut self, anchor: BlockId, head: BlockId) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.block_sel = Some(BlockSel { anchor, head });
        self.extra_sels.clear();
        self.cell_sel = None;
    }

    pub fn block_order(&self, visible: bool) -> Vec<BlockId> {
        fn walk(blocks: &[Block], visible: bool, out: &mut Vec<BlockId>) {
            let mut hide_below: Option<u8> = None;
            for b in blocks {
                if visible && let Some(level) = hide_below {
                    match b.kind {
                        BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                        _ => continue,
                    }
                }
                if !matches!(b.kind, BlockKind::Column { .. }) {
                    out.push(b.id);
                }
                if let BlockKind::Heading { level, .. } = b.kind
                    && b.folded
                {
                    hide_below = Some(level);
                }
                if !(visible && b.folded) {
                    walk(&b.children, visible, out);
                }
                if let BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            walk(&cell.blocks, visible, out);
                        }
                    }
                }
            }
        }
        let mut out = vec![];
        walk(&self.doc.blocks, visible, &mut out);
        out
    }

    pub fn cell_vertical(&self, us: &[Unit], i: usize, down: bool) -> Option<Option<usize>> {
        let p = self.path(us[i].id)?;
        let ci = p.iter().rposition(|s| matches!(s, Seg::Cell(..)))?;
        let Seg::Cell(r, c, _) = p[ci] else { return None };
        let BlockKind::Table(t) = &block_at(&self.doc.blocks, &p[..ci])?.kind else { return None };
        let inside = |id: BlockId, rc: Option<(usize, usize)>| {
            self.path(id).is_some_and(|q| q.len() > ci && q[..ci] == p[..ci] && matches!(q[ci], Seg::Cell(qr, qc, _) if rc.is_none_or(|x| x == (qr, qc))))
        };
        let next = if down { Some(i + 1) } else { i.checked_sub(1) };
        if next.and_then(|n| us.get(n)).is_some_and(|u| inside(u.id, Some((r, c)))) {
            return None;
        }
        let tr = if down { Some(r + (t.rows[r][c].rowspan as usize).max(1)).filter(|&x| x < t.rows.len()) } else { r.checked_sub(1) };
        let mut order: Box<dyn Iterator<Item = usize>> = if down { Box::new(i + 1..us.len()) } else { Box::new((0..i).rev()) };
        Some(match tr {
            Some(tr) => {
                let to = t.origin(tr, c);
                order.find(|&k| inside(us[k].id, Some(to)))
            }
            None => order.find(|&k| !inside(us[k].id, None)),
        })
    }

    pub fn cell_step(&mut self, forward: bool) -> bool {
        let h = self.sel.head;
        let Some(p) = self.path(h.block) else { return false };
        let Some(i) = p.iter().rposition(|s| matches!(s, Seg::Cell(..))) else { return false };
        let Seg::Cell(r, c, _) = p[i] else { return false };
        let tpath = p[..i].to_vec();
        let Some(BlockKind::Table(t)) = block_at(&self.doc.blocks, &tpath).map(|b| &b.kind) else { return false };
        let cells: Vec<(usize, usize)> = t.cells().map(|(ri, ci, _)| (ri, ci)).collect();
        let Some(k) = cells.iter().position(|x| *x == (r, c)) else { return false };
        let target = if forward { cells.get(k + 1).copied() } else { k.checked_sub(1).map(|j| cells[j]) };
        let (tr, tc) = match target {
            Some(x) => x,
            None if forward => {
                self.checkpoint(EditKind::Other);
                let Some(Block { kind: BlockKind::Table(t), .. }) = block_at_mut(&mut self.doc.blocks, &tpath) else { return false };
                let n = t.rows.len();
                t.insert_row(n);
                (n, 0)
            }
            None => return true,
        };
        let Some(BlockKind::Table(t)) = block_at(&self.doc.blocks, &tpath).map(|b| &b.kind) else { return false };
        let ids: Vec<BlockId> = t.rows[tr][tc].blocks.iter().map(|b| b.id).collect();
        let inside = inside_of(path_index(&self.doc.blocks), &ids);
        let Some(last) = units(&self.doc).into_iter().rev().find(|u| inside(u.id)).map(|u| u.id) else { return true };
        self.break_coalescing();
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(last, self.len_of(last)));
        true
    }

    fn table_scope(&self, id: BlockId) -> Option<BlockId> {
        self.table_scope_at(&self.path(id)?)
    }

    fn table_scope_at(&self, p: &[Seg]) -> Option<BlockId> {
        let i = p.iter().rposition(|s| matches!(s, Seg::Cell(..)))?;
        block_at(&self.doc.blocks, &p[..i]).map(|b| b.id)
    }

    fn enclosing_table_in(&self, id: BlockId, scope: Option<BlockId>) -> Option<BlockId> {
        let mut t = self.table_scope(id);
        while let Some(tid) = t {
            let outer = self.table_scope(tid);
            if outer == scope {
                return Some(tid);
            }
            t = outer;
        }
        None
    }

    fn topmost_in(&self, ids: &[BlockId], paths: &HashMap<BlockId, Path>) -> Vec<BlockId> {
        let set: HashSet<&[Seg]> = ids.iter().filter_map(|id| paths.get(id)).map(|p| p.as_slice()).collect();
        ids.iter()
            .filter(|id| paths.get(id).is_some_and(|p| !(1..p.len()).any(|n| set.contains(&p[..n]))))
            .copied()
            .collect()
    }

    pub fn block_sel_ids(&self) -> Vec<BlockId> {
        let Some(bs) = self.block_sel else { return vec![] };
        let vis = self.block_order(true);
        let (Some(a), Some(h)) = (vis.iter().position(|x| *x == bs.anchor), vis.iter().position(|x| *x == bs.head))
        else {
            return vec![];
        };
        let (s, e) = if a <= h { (a, h) } else { (h, a) };
        let all = self.block_order(false);
        let first = all.iter().position(|x| *x == vis[s]).unwrap();
        let next_vis = vis.get(e + 1).and_then(|n| all.iter().position(|x| x == n)).unwrap_or(all.len());
        let paths = path_index(&self.doc.blocks);
        let last_path = &paths[&vis[e]];
        let mut end = all.iter().position(|x| *x == vis[e]).unwrap();
        while end + 1 < next_vis {
            if !covers(&last_path[..last_path.len() - 1], &paths[&all[end + 1]]) {
                break;
            }
            end += 1;
        }
        self.topmost_in(&all[first..=end], &paths)
    }

    pub fn trailing_line(&mut self) -> BlockId {
        if let Some(last) = self.doc.blocks.last()
            && matches!(last.kind, BlockKind::Text)
            && last.text.is_empty()
            && last.children.is_empty()
        {
            return last.id;
        }
        self.checkpoint(EditKind::Other);
        let b = Block::text("");
        let id = b.id;
        self.doc.blocks.push(b);
        id
    }

    pub fn block_sel_move(&mut self, down: bool, extend: bool) {
        let Some(bs) = self.block_sel else { return };
        let scope = self.table_scope(bs.head);
        let paths = path_index(&self.doc.blocks);
        let vis: Vec<BlockId> = self
            .block_order(true)
            .into_iter()
            .filter(|id| paths.get(id).and_then(|p| self.table_scope_at(p)) == scope)
            .collect();
        let Some(i) = vis.iter().position(|x| *x == bs.head) else { return };
        let ids = self.block_sel_ids();
        let next = if down {
            let last = if extend { bs.head } else { *ids.last().unwrap_or(&bs.head) };
            let lp = paths.get(&last).cloned().unwrap_or_default();
            let li = vis.iter().position(|x| *x == last).unwrap_or(i);
            vis[li + 1..].iter().copied().find(|id| paths.get(id).is_some_and(|p| extend || !covers(&lp, p)))
        } else {
            let first = if extend { bs.head } else { *ids.first().unwrap_or(&bs.head) };
            let fi = vis.iter().position(|x| *x == first).unwrap_or(i);
            fi.checked_sub(1).map(|k| vis[k])
        };
        match next {
            Some(n) if extend => self.select_range(bs.anchor, n),
            Some(n) => self.select_block(n),
            None if down && !extend && scope.is_none() => {
                let id = self.trailing_line();
                self.block_sel = None;
                self.extra_sels.clear();
                self.sel = Selection::caret(Pos::new(id, 0));
            }
            None => {}
        }
    }

    pub fn block_sel_horizontal(&mut self, right: bool) {
        let Some(bs) = self.block_sel else { return };
        let id = bs.head;
        let Some(b) = self.block(id) else { return };
        let foldable = self.can_fold(id);
        if right {
            if b.folded {
                self.toggle_fold(id);
            } else if let Some(c) = b.children.iter().find(|c| !matches!(c.kind, BlockKind::Column { .. })).or_else(|| {
                b.children.first().and_then(|col| col.children.first())
            }) {
                let c = c.id;
                self.select_block(c);
            }
        } else if foldable && !b.folded && b.kind.has_text() {
            self.toggle_fold(id);
            self.select_block(id);
        } else {
            let mut p = self.parent_of(id).map(|p| (p.id, matches!(p.kind, BlockKind::Column { .. })));
            if let Some((pid, true)) = p {
                p = self.parent_of(pid).map(|g| (g.id, false));
            }
            if let Some((pid, _)) = p {
                self.select_block(pid);
            }
        }
    }

    pub fn block_sel_to_edge(&mut self, down: bool) {
        let cur = self.block_sel.map(|b| b.head).unwrap_or(self.sel.head.block);
        if cur == TITLE {
            let first = self.doc.blocks.first().map(|b| b.id);
            let last = self.doc.blocks.last().map(|b| b.id);
            if let (Some(f), Some(l)) = (first, last) {
                self.select_range(f, l);
            }
            return;
        }
        let Some(p) = self.path(cur) else { return };
        let mut base = 0;
        for n in (1..p.len()).rev() {
            if matches!(p[n], Seg::Cell(..)) {
                base = n;
                break;
            }
            let anc = block_at(&self.doc.blocks, &p[..n]).unwrap();
            if matches!(anc.kind, BlockKind::Callout { .. } | BlockKind::Column { .. } | BlockKind::Quote) {
                base = n;
                break;
            }
        }
        let top = block_at(&self.doc.blocks, &p[..=base]).unwrap().id;
        let siblings: Vec<BlockId> = match parent_path(&p[..=base]) {
            None => self.doc.blocks.iter().map(|b| b.id).collect(),
            Some(pp) => {
                let parent = block_at(&self.doc.blocks, pp).unwrap();
                match (p[base], &parent.kind) {
                    (Seg::Cell(r, c, _), BlockKind::Table(t)) => t.rows[r][c].blocks.iter().map(|b| b.id).collect(),
                    _ => parent.children.iter().map(|b| b.id).collect(),
                }
            }
        };
        let edge = if down { *siblings.last().unwrap() } else { siblings[0] };
        self.select_range(top, edge);
    }

    pub fn extend_into_blocks(&mut self, down: bool) {
        let id = self.sel.head.block;
        if id == TITLE {
            return;
        }
        self.select_block(id);
        self.block_sel_move(down, true);
    }

    pub fn paste_over_block_sel(&mut self) {
        let ids = self.block_sel_ids();
        let Some(&last) = ids.last() else { return };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let p = Block::text("");
        let nid = p.id;
        self.insert_after(last, p);
        for id in ids.iter().rev() {
            self.remove_subtree(*id);
        }
        self.normalize();
        self.block_sel = None;
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(nid, 0));
        self.fix_selection();
    }

    pub fn delete_selected_blocks(&mut self) {
        let ids = self.block_sel_ids();
        if ids.is_empty() {
            return;
        }
        self.hinted(&ids, Some(1), |me| {
            me.checkpoint(EditKind::Other);
            me.break_coalescing();
            let us = me.units();
            let inside = inside_of(path_index(&me.doc.blocks), &ids);
            let first_unit = us.iter().position(|u| inside(u.id));
            let prev = first_unit.and_then(|i| us[..i].iter().rev().find(|u| u.id == TITLE || !inside(u.id)));
            for id in ids.iter().rev() {
                me.remove_subtree(*id);
            }
            me.normalize();
            me.block_sel = None;
            me.extra_sels.clear();
            match prev.copied() {
                Some(u) if u.id == TITLE => {
                    let first = me.doc.blocks[0].id;
                    me.caret_to_start(first);
                }
                Some(u) if u.text => me.sel = Selection::caret(Pos::new(u.id, me.len_of(u.id))),
                Some(u) => {
                    me.sel = Selection::caret(Pos::new(u.id, 0));
                    me.select_block(u.id);
                }
                None => {
                    let first = me.doc.blocks[0].id;
                    me.caret_to_start(first);
                }
            }
            me.fix_selection();
        });
    }

    fn caret_to_start(&mut self, id: BlockId) {
        let us = self.units();
        let inside = inside_of(path_index(&self.doc.blocks), &[id]);
        let target = us.iter().find(|u| inside(u.id)).map(|u| u.id).unwrap_or(id);
        self.sel = Selection::caret(Pos::new(target, 0));
    }

    pub fn enter_from_block_sel(&mut self) {
        let ids = self.block_sel_ids();
        let Some(last) = ids.last().copied() else { return };
        self.block_sel = None;
        self.extra_sels.clear();
        let us = self.units();
        let inside = inside_of(path_index(&self.doc.blocks), &ids);
        let target = us.iter().rev().find(|u| u.text && inside(u.id));
        if let Some(u) = target {
            self.sel = Selection::caret(Pos::new(u.id, self.len_of(u.id)));
        } else {
            self.checkpoint(EditKind::Other);
            let b = Block::text("");
            let id = b.id;
            self.insert_after(last, b);
            self.sel = Selection::caret(Pos::new(id, 0));
        }
    }

    pub fn select_all(&mut self) {
        self.extra_sels.clear();
        if self.block_sel.is_none() {
            let (s, e) = self.ordered();
            if s.block == e.block && self.text_of(s.block).is_some() {
                let len = self.len_of(s.block);
                if len > 0 && !(s.offset == 0 && e.offset == len) {
                    self.sel = Selection { anchor: Pos::new(s.block, 0), head: Pos::new(s.block, len) };
                    return;
                }
            }
        }
        let current: Vec<BlockId> = if self.block_sel.is_some() {
            self.block_sel_ids()
        } else {
            let (s, e) = self.ordered();
            if s.block == TITLE {
                vec![]
            } else if s.block == e.block {
                vec![s.block]
            } else {
                self.selected_blocks()
            }
        };
        let paths = path_index(&self.doc.blocks);
        let chains: Vec<Vec<Stop>> = current.iter().filter_map(|id| paths.get(id)).map(|p| self.stop_chain(p)).collect();
        let candidates: Vec<Stop> = match chains.first() {
            Some(c) => c.iter().filter(|s| chains.iter().all(|o| o.contains(s))).cloned().collect(),
            None => vec![Stop::Root],
        };
        for stop in candidates {
            let content = self.stop_content(&stop);
            if content != current && !content.is_empty() {
                let vis: HashSet<BlockId> = self.block_order(true).into_iter().collect();
                let mut shown = content.iter().filter(|id| vis.contains(id));
                if let Some(&first) = shown.next() {
                    self.select_range(first, shown.next_back().copied().unwrap_or(first));
                    return;
                }
            }
        }
    }

    fn stop_chain(&self, path: &[Seg]) -> Vec<Stop> {
        let mut out = vec![];
        for n in (1..=path.len()).rev() {
            let b = block_at(&self.doc.blocks, &path[..n]).unwrap();
            if matches!(b.kind, BlockKind::Table(_) | BlockKind::Callout { .. }) {
                out.push(Stop::Block(b.id));
            }
            if n >= 2
                && let Seg::Cell(r, c, _) = path[n - 1]
            {
                let t = block_at(&self.doc.blocks, &path[..n - 1]).unwrap().id;
                out.push(Stop::Cell(t, r, c));
            }
        }
        out.push(Stop::Root);
        out
    }

    fn stop_content(&self, s: &Stop) -> Vec<BlockId> {
        match *s {
            Stop::Root => self.doc.blocks.iter().map(|b| b.id).collect(),
            Stop::Block(id) => vec![id],
            Stop::Cell(t, r, c) => match self.block(t).map(|b| &b.kind) {
                Some(BlockKind::Table(tb)) => tb.rows[r][c].blocks.iter().map(|b| b.id).collect(),
                _ => vec![],
            },
        }
    }

    pub fn markdown_enabled(&self, id: BlockId) -> bool {
        id != TITLE
            && self.kind_of(id).is_some_and(|k| {
                matches!(
                    k,
                    BlockKind::Text | BlockKind::Heading { .. } | BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }
                )
            })
    }

    fn parent_kind_is(&self, id: BlockId, f: fn(&BlockKind) -> bool) -> bool {
        self.parent_of(id).is_some_and(|p| f(&p.kind))
    }

    fn block_trigger(&self, id: BlockId, prefix: &str, enter: bool) -> Option<(BlockKind, bool)> {
        let prefix = &ascii_marker(prefix);
        let cur = self.kind_of(id)?;
        let in_cell = self.is_in_table(id);
        let in_quote = self.parent_kind_is(id, |k| matches!(k, BlockKind::Quote));
        let in_callout = self.parent_kind_is(id, |k| matches!(k, BlockKind::Callout { .. }));
        let code = |lang: &str| -> Option<(BlockKind, bool)> {
            if lang.contains(char::is_whitespace) || in_callout {
                return None;
            }
            if lang.is_empty() {
                Some((BlockKind::new_code(None), false))
            } else {
                Some((BlockKind::new_code(Some(crate::lang::resolve(lang))), true))
            }
        };
        if enter {
            return prefix.strip_prefix("```").and_then(code);
        }
        let body = prefix.strip_suffix(' ')?;
        match body {
            "-" | "*" | "+" => return Some((BlockKind::Bullet, false)),
            "[]" | "[ ]" | "【】" => return Some((BlockKind::Todo { done: false }, false)),
            ">" | "|" | "》" if !in_cell && !in_quote => return Some((BlockKind::Quote, false)),
            _ => {}
        }
        if !body.is_empty() && body.len() <= 9 && body.bytes().all(|c| c == b'#') {
            let level = body.len() as u8;
            if matches!(cur, BlockKind::Heading { level: l, .. } if *l == level) {
                return None;
            }
            return Some((BlockKind::Heading { level, seq_auto: false }, false));
        }
        if let Some(num) = body.strip_suffix('.').or_else(|| body.strip_suffix('。'))
            && !num.is_empty()
            && num.bytes().all(|c| c.is_ascii_digit())
        {
            let n: u32 = num.parse().ok()?;
            if let BlockKind::Heading { level, .. } = cur {
                return (!self.markdown).then_some((BlockKind::Heading { level: *level, seq_auto: true }, false));
            }
            return Some((BlockKind::Ordered { seq: (n != 1).then_some(n) }, false));
        }
        if let BlockKind::Heading { level, .. } = cur
            && !self.markdown
            && let Some(num) = body.strip_suffix('.').or_else(|| body.strip_suffix('。'))
            && num.contains('.')
            && num.split('.').all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
        {
            return Some((BlockKind::Heading { level: *level, seq_auto: true }, false));
        }
        if let Some(lang) = body.strip_prefix("```") {
            return code(lang);
        }
        None
    }

    pub fn markdown_block_shortcut(&mut self) -> bool {
        self.typing.md_shortcuts && self.markdown_block_trigger(false)
    }

    pub fn markdown_enter_shortcut(&mut self) -> bool {
        self.typing.md_shortcuts
            && (self.markdown_divider() || self.markdown_display_equation().is_some() || self.markdown_block_trigger(true))
    }

    pub fn markdown_display_equation(&mut self) -> Option<Pos> {
        let p = self.sel.head;
        if !self.extra_sels.is_empty()
            || !self.typing.md_shortcuts
            || !self.sel.is_collapsed()
            || !self.markdown_enabled(p.block)
            || self.is_in_table(p.block)
            || self.parent_kind_is(p.block, |k| matches!(k, BlockKind::Callout { .. }))
        {
            return None;
        }
        let text = &self.text_of(p.block)?.text;
        if text != "$$" || p.offset != text.len() {
            return None;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.turn_one(p.block, BlockKind::Text);
        let mut ins = RichText::default();
        ins.push(EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(String::new()))), ..Marks::default() });
        if let Some(b) = self.block_mut(p.block) {
            b.text = ins;
            b.align = Align::Center;
        }
        self.normalize();
        let eq = Pos::new(p.block, 0);
        self.sel = Selection::caret(Pos::new(p.block, EQUATION.len()));
        Some(eq)
    }

    fn markdown_block_trigger(&mut self, enter: bool) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let prefix = self.text_of(p.block).unwrap().text[..p.offset].to_string();
        let Some((kind, explicit_code)) = self.block_trigger(p.block, &prefix, enter) else { return false };
        let explicit = if explicit_code && let BlockKind::Code { lang, .. } = &kind {
            Some((p.block, lang.clone()))
        } else {
            None
        };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let t = self.text_mut(p.block).unwrap();
        t.replace(0..p.offset, &RichText::default());
        if matches!(kind, BlockKind::Quote) {
            self.wrap_blocks(&[p.block], kind);
        } else {
            if matches!(kind, BlockKind::Code { .. })
                && let Some(b) = self.block_mut(p.block)
            {
                b.text = RichText::plain(b.text.text.clone());
            }
            self.turn_one(p.block, kind);
        }
        self.normalize();
        self.sel = Selection::caret(Pos::new(p.block, 0));
        self.last_explicit_code = explicit;
        true
    }

    pub fn markdown_divider(&mut self) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.md_shortcuts || !self.sel.is_collapsed() || !self.markdown_enabled(p.block) || self.is_in_table(p.block) {
            return false;
        }
        let in_callout = self.parent_kind_is(p.block, |k| matches!(k, BlockKind::Callout { .. }));
        let text = &self.text_of(p.block).unwrap().text;
        let head = text[..p.offset].trim_end_matches(' ');
        if in_callout || !matches!(head, "---" | "***") {
            return false;
        }
        let tail = self.text_mut(p.block).unwrap().split_off(p.offset);
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let id = p.block;
        let path = self.path(id).unwrap();
        let (list, i) = container_mut(&mut self.doc.blocks, &path).unwrap();
        let old = std::mem::replace(&mut list[i], Block::new(BlockKind::Divider, RichText::default()));
        let mut nb = Block::new(BlockKind::Text, tail);
        nb.children = old.children;
        let nid = nb.id;
        list.insert(i + 1, nb);
        self.sel = Selection::caret(Pos::new(nid, 0));
        true
    }

    pub fn autolink(&mut self) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let Some(t) = self.text_of(p.block) else { return false };
        let Some(before) = t.text[..p.offset].strip_suffix(' ') else { return false };
        let start = before.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
        let word = before[start..].trim_end_matches(|c: char| ".,;:!?)]}'\"。，；：！？）】、".contains(c));
        let lower = word.to_ascii_lowercase();
        let rest = ["https://", "http://", "www."].iter().find_map(|s| lower.strip_prefix(s));
        if !rest.is_some_and(|r| r.len() > 1 && r.contains(|c: char| c.is_alphanumeric())) {
            return false;
        }
        let range = start..start + word.len();
        if t.slice(range.clone()).runs.iter().any(|r| r.marks.link.is_some() || r.marks.code || r.marks.inline.is_some()) {
            return false;
        }
        let href = if lower.starts_with("www.") { format!("https://{word}") } else { word.to_string() };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.text_mut(p.block).unwrap().update_marks(range, |m| m.link = Some(href.clone()));
        true
    }

    pub fn space_typed(&mut self, n: usize) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.sel.is_collapsed() || self.is_code(p.block) { return false; }
        let Some(start) = p.offset.checked_sub(n) else { return false };
        let Some(t) = self.text_of(p.block) else { return false };
        let gaps: Vec<usize> = crate::spacing::text_gaps(t).into_iter().filter(|g| (start..p.offset).contains(g)).collect();
        if gaps.is_empty() { return false; }
        let before = self.block_text_flags(p.block);
        self.checkpoint_text_block(EditKind::Typing, p.block);
        crate::spacing::insert_spaces(self.text_mut(p.block).unwrap(), &gaps);
        self.sel = Selection::caret(Pos::new(p.block, p.offset + gaps.len()));
        self.finish_text_edit(p.block, before, true);
        true
    }

    fn code_at(&self, id: BlockId, offset: usize) -> bool {
        self.is_code(id) || self.text_of(id).is_some_and(|t| t.marks_at(offset).code)
    }

    pub fn smart_typed(&mut self, typed: &str) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.smart_punct || !self.sel.is_collapsed() || !matches!(typed, "\"" | "'" | "-" | ".") || p.block == TITLE || self.code_at(p.block, p.offset) { return false; }
        let Some(t) = self.text_of(p.block) else { return false };
        let before = &t.text[..p.offset];
        let Some(head) = before.strip_suffix(typed) else { return false };
        let prev = head.chars().last();
        let opens = prev.is_none_or(|c| c.is_whitespace() || "([{<（【「『《“‘—–".contains(c));
        let (from, with) = match typed {
            "\"" => (p.offset - 1, if opens { "“" } else { "”" }),
            "'" => (p.offset - 1, if opens { "‘" } else { "’" }),
            "-" if head.ends_with('-') && !head.trim_start_matches(['-', ' ']).is_empty() && !head.ends_with("--") => (p.offset - 2, "—"),
            "." if head.ends_with("..") && !head.ends_with("...") => (p.offset - 3, "…"),
            _ => return false,
        };
        let before = self.block_text_flags(p.block);
        self.checkpoint_text_block(EditKind::Typing, p.block);
        let marks = self.text_of(p.block).unwrap().marks_at(from);
        let t = self.text_mut(p.block).unwrap();
        t.replace_plain(from..p.offset, with, marks);
        self.sel = Selection::caret(Pos::new(p.block, from + with.len()));
        self.finish_text_edit(p.block, before, true);
        true
    }

    pub fn calc_typed(&mut self, typed: &str) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.calc || !self.sel.is_collapsed() || !matches!(typed, "=" | "＝") || p.block == TITLE || self.code_at(p.block, p.offset) { return false; }
        let Some(t) = self.text_of(p.block) else { return false };
        if t.text[p.offset..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '=' | '＝')) { return false; }
        let Some(n) = t.text[..p.offset].strip_suffix(typed).and_then(super::calc::answer) else { return false };
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let marks = self.text_of(p.block).unwrap().marks_at(p.offset);
        let mut r = RichText::default();
        r.push(&n, marks);
        self.text_mut(p.block).unwrap().replace(p.offset..p.offset, &r);
        self.sel = Selection::caret(Pos::new(p.block, p.offset + n.len()));
        true
    }

    fn closer(typed: &str) -> Option<char> {
        let mut cs = typed.chars();
        let c = cs.next()?;
        cs.next().is_none().then(|| PAIRS.iter().find(|(o, _)| *o == c).map(|(_, e)| *e)).flatten()
    }

    pub fn pair_before(&mut self, typed: &str) -> bool {
        if !self.extra_sels.is_empty() || !self.typing.auto_pair || self.sel.head.block == TITLE { return false; }
        let (a, b) = (self.sel.anchor, self.sel.head);
        if !self.sel.is_collapsed() {
            let Some(close) = Self::closer(typed) else { return false };
            if a.block != b.block || self.text_of(a.block).is_none() { return false; }
            let (s, e) = (a.offset.min(b.offset), a.offset.max(b.offset));
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
            let t = self.text_mut(a.block).unwrap();
            let (ms, me) = (t.marks_at(s), t.marks_at(e));
            let mut c = RichText::default();
            c.push(&close.to_string(), me);
            t.replace(e..e, &c);
            let mut o = RichText::default();
            o.push(typed, ms);
            t.replace(s..s, &o);
            let n = typed.len();
            self.sel = Selection { anchor: Pos::new(a.block, s + n), head: Pos::new(a.block, e + n) };
            return true;
        }
        let Some(t) = self.text_of(b.block) else { return false };
        let mut cs = typed.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else { return false };
        let closes = PAIRS.iter().any(|(_, e)| *e == c);
        if closes && t.text[b.offset..].starts_with(c) {
            self.break_coalescing();
            self.sel = Selection::caret(Pos::new(b.block, b.offset + c.len_utf8()));
            return true;
        }
        false
    }

    pub fn pair_typed(&mut self, typed: &str) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.auto_pair || !self.sel.is_collapsed() || p.block == TITLE { return false; }
        let Some(close) = Self::closer(typed) else { return false };
        let Some(t) = self.text_of(p.block) else { return false };
        if !t.text[..p.offset].ends_with(typed) { return false; }
        let next = t.text[p.offset..].chars().next();
        if !next.is_none_or(|c| c.is_whitespace() || PAIRS.iter().any(|(_, e)| *e == c) || "，。、；：！？,.;:!?".contains(c)) { return false; }
        let quote = typed.chars().next().is_some_and(|o| o == close);
        if quote && t.text[..p.offset - typed.len()].chars().last().is_some_and(|c| c.is_alphanumeric() || c == close) { return false; }
        if typed == "`" && self.code_at(p.block, p.offset) && !self.is_code(p.block) { return false; }
        let marks = t.marks_at(p.offset);
        let before = self.block_text_flags(p.block);
        self.checkpoint_text_block(EditKind::Typing, p.block);
        let mut buf = [0u8; 4];
        let close_str = close.encode_utf8(&mut buf);
        let t = self.text_mut(p.block).unwrap();
        t.insert_plain(p.offset, close_str, marks);
        self.sel = Selection::caret(p);
        self.finish_text_edit(p.block, before, true);
        true
    }

    pub fn unpair_backspace(&mut self) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.auto_pair || !self.sel.is_collapsed() || p.block == TITLE { return false; }
        let Some(t) = self.text_of(p.block) else { return false };
        let Some(o) = t.text[..p.offset].chars().last() else { return false };
        let Some(&(_, e)) = PAIRS.iter().find(|(x, _)| *x == o) else { return false };
        if !t.text[p.offset..].starts_with(e) { return false; }
        let (from, to) = (p.offset - o.len_utf8(), p.offset + e.len_utf8());
        let before = self.block_text_flags(p.block);
        self.checkpoint_text_block(EditKind::Delete, p.block);
        let t = self.text_mut(p.block).unwrap();
        t.delete_range(from..to);
        self.sel = Selection::caret(Pos::new(p.block, from));
        self.finish_text_edit(p.block, before, true);
        true
    }

    pub fn space_document(&mut self) -> usize {
        let mut plan = vec![];
        let title = crate::spacing::text_gaps(&self.doc.title);
        if !title.is_empty() { plan.push((TITLE, title)); }
        self.doc.for_each_block(|b| if b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }) {
            let g = crate::spacing::text_gaps(&b.text);
            if !g.is_empty() { plan.push((b.id, g)); }
        });
        if plan.is_empty() { return 0; }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        for (id, gaps) in &plan {
            if let Some(t) = self.text_mut(*id) { crate::spacing::insert_spaces(t, gaps); }
            for p in [&mut self.sel.anchor, &mut self.sel.head] {
                if p.block == *id { p.offset += gaps.iter().filter(|g| **g < p.offset).count(); }
            }
            for s in &mut self.extra_sels {
                for p in [&mut s.anchor, &mut s.head] {
                    if p.block == *id { p.offset += gaps.iter().filter(|g| **g < p.offset).count(); }
                }
            }
        }
        if !self.extra_sels.is_empty() {
            self.normalize_extra_sels();
        }
        plan.iter().map(|(_, g)| g.len()).sum()
    }

    pub fn markdown_inline_shortcut(&mut self) -> bool {
        let p = self.sel.head;
        if !self.extra_sels.is_empty() || !self.typing.md_shortcuts || !self.sel.is_collapsed() || !self.markdown_enabled(p.block) {
            return false;
        }
        let Some(t) = self.text_of(p.block) else { return false };
        let before = &t.text[..p.offset];
        let after = &t.text[p.offset..];
        type Setter = fn(&mut Marks);
        let rules: [(&str, Setter, bool); 9] = [
            ("***", |m| { m.bold = true; m.italic = true }, false),
            ("___", |m| { m.bold = true; m.italic = true }, true),
            ("**", |m| m.bold = true, false),
            ("__", |m| m.bold = true, true),
            ("*", |m| m.italic = true, false),
            ("_", |m| m.italic = true, true),
            ("~~", |m| m.strike = true, false),
            ("~", |m| m.underline = true, true),
            ("`", |m| m.code = true, false),
        ];
        for delim in ["$$", "$"] {
            if !before.ends_with(delim) || t.slice(0..p.offset).runs.last().is_some_and(|r| r.marks.code) {
                continue;
            }
            let inner_end = before.len() - delim.len();
            let Some(open) = before[..inner_end].rfind(delim) else { continue };
            let Some(src) = equation_between(t, open, inner_end, delim) else { continue };
            self.make_equation(p.block, open..p.offset, open + delim.len(), src);
            self.sel = Selection::caret(Pos::new(p.block, open + EQUATION.len()));
            return true;
        }
        for (delim, set, bounded) in rules {
            if !before.ends_with(delim) {
                continue;
            }
            let inner_end = before.len() - delim.len();
            let Some(open) = before[..inner_end].rfind(delim) else { continue };
            let inner = &before[open + delim.len()..inner_end];
            let dc = delim.chars().next().unwrap();
            if inner.is_empty() || inner.starts_with(char::is_whitespace) || inner.starts_with(dc) || inner.ends_with(dc) {
                continue;
            }
            if before[..open].ends_with(dc) {
                continue;
            }
            if bounded && !(md_boundary(before[..open].chars().next_back()) && md_boundary(after.chars().next())) {
                continue;
            }
            if self.typing.calc && delim == "*" && before[..open].trim_end().ends_with(|c: char| c.is_ascii_digit() || matches!(c, ')' | '）')) && inner.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '(' | '（' | '√' | '-' | '.')) {
                continue;
            }
            if dc != '`' && t.slice(open..inner_end).runs.iter().any(|r| r.marks.code) {
                continue;
            }
            let mut core_inner = t.slice(open + delim.len()..inner_end);
            if core_inner.runs.iter().all(|r| {
                let mut m = r.marks.clone();
                set(&mut m);
                m == r.marks
            }) {
                continue;
            }
            let len = core_inner.len();
            core_inner.update_marks(0..len, set);
            self.checkpoint(EditKind::Other);
            self.break_coalescing();
            let t = self.text_mut(p.block).unwrap();
            t.replace(open..p.offset, &core_inner);
            let end = open + len;
            self.sel = Selection::caret(Pos::new(p.block, end));
            let mut m = self.text_of(p.block).unwrap().marks_at(end);
            m.bold = false;
            m.italic = false;
            m.underline = false;
            m.strike = false;
            m.code = false;
            self.pending_marks = Some(m);
            return true;
        }
        if equation_around(t, p.offset).is_some() { self.typed_in_equation = Some(p); }
        false
    }

    pub fn equation_on_leave(&mut self) -> bool {
        let Some(Pos { block, offset }) = self.typed_in_equation.take() else { return false };
        if !self.markdown_enabled(block) { return false; }
        let Some(t) = self.text_of(block) else { return false };
        let at = offset.min(t.len());
        if !t.text.is_char_boundary(at) { return false; }
        let Some((range, inner, src)) = equation_around(t, at) else { return false };
        let head = self.sel.head;
        if self.sel.is_collapsed() && self.block_sel.is_none() && self.cell_sel.is_none() && head.block == block
            && equation_around(t, head.offset).is_some_and(|(r, ..)| r.start == range.start) {
            self.typed_in_equation = Some(head);
            return false;
        }
        let shrink = range.len() - EQUATION.len();
        self.make_equation(block, range.clone(), inner, src);
        for p in [&mut self.sel.anchor, &mut self.sel.head] {
            if p.block == block && p.offset >= range.end { p.offset -= shrink; }
            else if p.block == block && p.offset > range.start { p.offset = range.start + EQUATION.len(); }
        }
        if !self.extra_sels.is_empty() {
            for s in &mut self.extra_sels {
                for p in [&mut s.anchor, &mut s.head] {
                    if p.block == block && p.offset >= range.end { p.offset -= shrink; }
                    else if p.block == block && p.offset > range.start { p.offset = range.start + EQUATION.len(); }
                }
            }
            self.normalize_extra_sels();
        }
        true
    }

    fn make_equation(&mut self, block: BlockId, range: Range<usize>, inner: usize, src: String) {
        let t = self.text_of(block).unwrap();
        let mut marks = t.marks_at(inner);
        marks.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src)));
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let mut ins = RichText::default();
        ins.push(EQUATION, marks);
        self.text_mut(block).unwrap().replace(range, &ins);
    }

    pub fn paste_blocks(&mut self, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        if self.paste_table_matrix(&blocks) {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        let p = self.delete_selection_inner();
        let mut blocks: Vec<Block> = blocks.iter().map(|b| b.fresh_ids()).collect();
        self.pasted_comments(&mut blocks);
        let is_plain = |b: &Block| matches!(b.kind, BlockKind::Text) && b.children.is_empty();
        if p.block == TITLE {
            let first = blocks.remove(0);
            let text = first.text.plain_text().replace('\n', " ");
            self.text_mut(TITLE).unwrap().insert_plain(p.offset, &text, Marks::default());
            self.sel = Selection::caret(Pos::new(TITLE, p.offset + text.len()));
            let last = blocks.last().map(|b| b.id);
            self.insert_all_after(TITLE, blocks);
            if let Some(prev) = last {
                self.normalize();
                self.caret_to_end_of(prev);
            }
            return;
        }
        if self.is_code(p.block) {
            fn flat(blocks: &[Block], depth: usize, out: &mut Vec<String>) {
                for b in blocks {
                    if b.kind.has_text() {
                        for line in b.text.plain_text().split('\n') {
                            out.push(format!("{}{line}", "  ".repeat(depth)));
                        }
                    }
                    if let BlockKind::Table(t) = &b.kind {
                        for (_, _, c) in t.cells() {
                            flat(&c.blocks, depth, out);
                        }
                    }
                    let nested = b.kind.has_text() && !b.kind.is_container();
                    flat(&b.children, depth + nested as usize, out);
                }
            }
            let mut lines = vec![];
            flat(&blocks, 0, &mut lines);
            let text = lines.join("\n");
            let t = self.text_mut(p.block).unwrap();
            t.insert_plain(p.offset, &text, Marks::default());
            self.sel = Selection::caret(Pos::new(p.block, p.offset + text.len()));
            return;
        }
        if self.is_in_table(p.block) {
            let n = blocks.len();
            blocks.retain(|b| !matches!(b.kind, BlockKind::Table(_)));
            if blocks.len() < n {
                self.notice = Some("当前位置不支持粘贴表格");
            }
            if blocks.is_empty() {
                return;
            }
        }
        let Some(cur) = self.block(p.block).cloned().filter(|b| b.kind.has_text()) else {
            let last = blocks.last().unwrap().id;
            self.insert_all_after(p.block, blocks);
            self.normalize();
            self.caret_to_end_of(last);
            return;
        };
        let tail = self.text_mut(p.block).unwrap().split_off(p.offset);
        let mut caret = Pos::new(p.block, p.offset);
        if is_plain(&blocks[0]) {
            let first = blocks.remove(0);
            let t = self.text_mut(p.block).unwrap();
            t.append(&first.text);
            caret = Pos::new(p.block, t.len());
        }
        let first_inserted = blocks.first().map(|b| b.id);
        let last_inserted = blocks.last().map(|b| b.id);
        let head_empty = self.len_of(p.block) == 0;
        self.insert_all_after(p.block, blocks);
        if let Some(last) = last_inserted {
            let replace_head = head_empty
                && cur.children.is_empty()
                && (matches!(cur.kind, BlockKind::Text)
                    || (matches!(cur.kind, BlockKind::Heading { .. })
                        && first_inserted.is_some_and(|id| matches!(self.kind_of(id), Some(BlockKind::Heading { .. })))));
            let last_is_text = self.block(last).is_some_and(|b| {
                b.kind.has_text()
                    && !matches!(b.kind, BlockKind::Code { .. })
                    && (!matches!(b.kind, BlockKind::Heading { .. }) || matches!(cur.kind, BlockKind::Heading { .. }))
            });
            if last_is_text {
                let len = self.len_of(last);
                self.text_mut(last).unwrap().append(&tail);
                caret = Pos::new(last, len);
                if replace_head {
                    self.remove_subtree(p.block);
                }
            } else {
                if !tail.is_empty() {
                    let nb = Block::new(cur.kind.clone().reset_for_split(), tail);
                    self.insert_after(last, nb);
                }
                if replace_head {
                    self.remove_subtree(p.block);
                }
                self.normalize();
                self.caret_to_end_of(last);
                return;
            }
        } else {
            self.text_mut(p.block).unwrap().append(&tail);
        }
        self.normalize();
        self.sel = Selection::caret(caret);
    }

    pub fn caret_to_end_of(&mut self, id: BlockId) {
        fn last(b: &Block) -> Option<BlockId> {
            let inner = match &b.kind {
                BlockKind::Table(t) => t.rows.iter().flatten().rev().find_map(|c| c.blocks.iter().rev().find_map(last)),
                _ => b.children.iter().rev().find_map(last),
            };
            inner.or_else(|| (!b.kind.is_container() && !matches!(b.kind, BlockKind::Table(_))).then_some(b.id))
        }
        let target = self.block(id).and_then(last).unwrap_or(id);
        let len = self.len_of(target);
        self.extra_sels.clear();
        self.sel = Selection::caret(Pos::new(target, len));
    }

    pub fn paste_target_block(&self) -> BlockId {
        let (s, e) = self.ordered();
        if s == e || self.text_of(s.block).is_some() { s.block } else { e.block }
    }

    pub fn paste_text(&mut self, s: &str) {
        let s = crate::paste::normalize_paste_newlines(s);
        if !self.extra_sels.is_empty() {
            self.multi_paste_text(&s);
            return;
        }
        if !s.contains('\n') || self.is_code(self.paste_target_block()) {
            self.break_coalescing();
            self.insert_text(&s);
            self.break_coalescing();
            return;
        }
        let blocks: Vec<Block> = s.split('\n').map(Block::text).collect();
        self.paste_blocks(blocks);
    }

    pub fn paste_markdown(&mut self, s: &str) {
        let s = crate::paste::normalize_paste_newlines(s);
        if !self.extra_sels.is_empty() {
            self.multi_paste_text(&s);
            return;
        }
        let s = crate::paste::terminal_text(&s).unwrap_or(s);
        let id = self.paste_target_block();
        if id == TITLE || self.is_code(id) {
            return self.paste_text(&s);
        }
        let empty_target = self.sel.is_collapsed() && self.block_sel.is_none() && self.len_of(id) == 0;
        if !empty_target {
            let lines = s.lines().filter(|l| !l.trim().is_empty()).count();
            if lines > 1 {
                let off = crate::paste::Off { quote: self.parent_kind_is(id, |k| matches!(k, BlockKind::Quote)), code_divider: self.parent_kind_is(id, |k| matches!(k, BlockKind::Callout { .. })), ..Default::default() };
                let blocks = crate::paste::markdown_to_blocks(&s, off);
                if blocks.iter().any(|b| !matches!(b.kind, BlockKind::Text) || !b.children.is_empty()) {
                    return self.paste_blocks(blocks);
                }
            }
            return self.paste_blocks(crate::paste::markdown_inline_lines(&s));
        }
        let kind = self.kind_of(id).cloned();
        let off = crate::paste::Off {
            bullet: matches!(kind, Some(BlockKind::Bullet)),
            ordered: matches!(kind, Some(BlockKind::Ordered { .. })),
            todo: matches!(kind, Some(BlockKind::Todo { .. })),
            quote: self.parent_kind_is(id, |k| matches!(k, BlockKind::Quote)),
            code_divider: self.parent_kind_is(id, |k| matches!(k, BlockKind::Callout { .. })),
            file: false,
            alt: false,
        };
        let blocks = crate::paste::markdown_to_blocks(&s, off);
        if blocks.is_empty() {
            return self.paste_text(&s);
        }
        self.paste_blocks(blocks);
    }

    pub fn selected_blocks_content(&self) -> Vec<Block> {
        let index = block_index(&self.doc);
        if self.block_sel.is_some() {
            return self.block_sel_ids().iter().filter_map(|id| index.get(id).map(|b| (*b).clone())).collect();
        }
        let us = self.units();
        let pos = unit_positions(&us);
        let (s, e) = self.ordered_in(&us);
        let mut out = vec![];
        if s.block == e.block {
            if let Some(t) = self.text_of(s.block) {
                out.push(Block::new(BlockKind::Text, t.slice(s.offset..e.offset)));
            } else if let Some(b) = self.block(s.block) {
                out.push(b.clone());
            }
            return out;
        }
        if s.block == TITLE && s.offset < self.doc.title.len() {
            out.push(Block::new(BlockKind::Text, self.doc.title.slice(s.offset..self.doc.title.len())));
        }
        let (si, ei) = (pos.get(&s.block).copied().unwrap_or(0), pos.get(&e.block).copied().unwrap_or(0));
        let range = |id: BlockId, len: usize| {
            let i = *pos.get(&id)?;
            (si..=ei).contains(&i).then_some((if i == si { s.offset } else { 0 })..(if i == ei { e.offset } else { len }))
        };
        for id in self.selected_blocks() {
            let Some(b) = index.get(&id) else { continue };
            let mut b = (*b).clone();
            if let Some(r) = range(id, b.text.len()) {
                b.text = b.text.slice(r);
            }
            prune_after(&mut b, e, &pos);
            out.push(b);
        }
        out
    }

    fn ordered_sel_in(&self, sel: Selection, us: &[Unit]) -> (Pos, Pos) {
        if sel.anchor.block == sel.head.block {
            if sel.anchor.offset <= sel.head.offset { (sel.anchor, sel.head) } else { (sel.head, sel.anchor) }
        } else {
            let a = self.unit_index(us, sel.anchor.block).unwrap_or(0);
            let h = self.unit_index(us, sel.head.block).unwrap_or(0);
            if a <= h { (sel.anchor, sel.head) } else { (sel.head, sel.anchor) }
        }
    }

    fn ranges_disjoint(
        alo: (usize, usize),
        ahi: (usize, usize),
        blo: (usize, usize),
        bhi: (usize, usize),
    ) -> bool {
        let (alo, ahi, blo, bhi) = if alo <= blo { (alo, ahi, blo, bhi) } else { (blo, bhi, alo, ahi) };
        if alo == ahi && blo == bhi {
            alo != blo
        } else if alo == ahi || blo == bhi {
            ahi < blo
        } else {
            ahi <= blo
        }
    }

    pub fn has_extra_cursors(&self) -> bool {
        !self.extra_sels.is_empty()
    }

    pub fn all_selections(&self) -> Vec<Selection> {
        if self.extra_sels.is_empty() {
            return vec![self.sel];
        }
        let us = self.units();
        let idx = unit_positions(&us);
        let mut all = Vec::with_capacity(self.extra_sels.len() + 1);
        all.push(self.sel);
        all.extend(self.extra_sels.iter().copied());
        all.sort_by_key(|s| {
            let ui = idx.get(&s.head.block).copied().unwrap_or(usize::MAX);
            (ui, s.anchor.offset.min(s.head.offset), s.anchor.offset.max(s.head.offset))
        });
        all
    }

    pub fn extra_ranges_in(&self, id: BlockId) -> Vec<Range<usize>> {
        self.extra_sels
            .iter()
            .filter(|s| s.anchor.block == id && s.head.block == id && !s.is_collapsed())
            .map(|s| s.anchor.offset.min(s.head.offset)..s.anchor.offset.max(s.head.offset))
            .collect()
    }

    pub fn extra_carets_in(&self, id: BlockId) -> Vec<usize> {
        self.extra_sels
            .iter()
            .filter(|s| s.head.block == id && s.is_collapsed())
            .map(|s| s.head.offset)
            .collect()
    }

    pub fn clear_extra_cursors(&mut self) -> bool {
        if self.extra_sels.is_empty() {
            return false;
        }
        self.extra_sels.clear();
        self.last_edit = None;
        true
    }

    pub fn set_single_sel(&mut self, sel: Selection) {
        self.extra_sels.clear();
        self.sel = sel;
    }

    fn normalize_extra_sels(&mut self) {
        if self.extra_sels.is_empty() {
            return;
        }
        if self.block_sel.is_some()
            || self.cell_sel.is_some()
            || self.composition.is_some()
            || self.sel.anchor.block != self.sel.head.block
        {
            self.extra_sels.clear();
            return;
        }
        let us = self.units();
        let idx = unit_positions(&us);
        let clamp_intra = |sel: Selection| -> Option<(usize, usize, usize, bool)> {
            let b = sel.head.block;
            let &ui = idx.get(&b)?;
            let t = self.text_of(b)?;
            let clamp_off = |o: usize| t.text.floor_char_boundary(o.min(t.len()));
            let h = clamp_off(sel.head.offset);
            let a = if sel.anchor.block == b { clamp_off(sel.anchor.offset) } else { h };
            let (lo, hi) = if a <= h { (a, h) } else { (h, a) };
            Some((ui, lo, hi, h < a))
        };
        let Some(p) = clamp_intra(self.sel) else {
            self.extra_sels.clear();
            return;
        };
        let mut items: Vec<(usize, usize, usize, bool, bool)> = Vec::with_capacity(self.extra_sels.len() + 1);
        items.push((p.0, p.1, p.2, p.3, true));
        for &s in &self.extra_sels {
            if let Some(c) = clamp_intra(s) {
                items.push((c.0, c.1, c.2, c.3, false));
            }
        }
        items.sort_by_key(|&(ui, lo, hi, _, primary)| (ui, lo, hi, !primary));
        let mut merged: Vec<(usize, usize, usize, bool, bool)> = Vec::with_capacity(items.len());
        for cur in items {
            if let Some(prev) = merged.last_mut()
                && !Self::ranges_disjoint((prev.0, prev.1), (prev.0, prev.2), (cur.0, cur.1), (cur.0, cur.2))
            {
                let new_lo = prev.1.min(cur.1);
                let new_hi = prev.2.max(cur.2);
                let new_primary = prev.4 || cur.4;
                let new_rev = if cur.4 { cur.3 } else { prev.3 };
                *prev = (prev.0, new_lo, new_hi, new_rev, new_primary);
            } else {
                merged.push(cur);
            }
        }
        self.extra_sels.clear();
        for (ui, lo, hi, rev, primary) in merged {
            let b = us[ui].id;
            let sel = if rev {
                Selection { anchor: Pos::new(b, hi), head: Pos::new(b, lo) }
            } else {
                Selection { anchor: Pos::new(b, lo), head: Pos::new(b, hi) }
            };
            if primary {
                self.sel = sel;
            } else {
                self.extra_sels.push(sel);
            }
        }
    }

    pub fn add_cursor(&mut self, pos: Pos) -> bool {
        if self.composition.is_some() {
            self.finish_composition();
        }
        let Some(t) = self.text_of(pos.block) else {
            return false;
        };
        let us = self.units();
        if !us.iter().any(|u| u.id == pos.block && u.text) {
            return false;
        }
        let off = t.text.floor_char_boundary(pos.offset.min(t.len()));
        let target = Pos::new(pos.block, off);
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        let hits = |s: Selection| {
            s.anchor.block == target.block && s.head.block == target.block && {
                let lo = s.anchor.offset.min(s.head.offset);
                let hi = s.anchor.offset.max(s.head.offset);
                target.offset >= lo && target.offset <= hi
            }
        };
        if let Some(ix) = self.extra_sels.iter().position(|&s| hits(s)) {
            self.extra_sels.remove(ix);
            return true;
        }
        if hits(self.sel) && !self.extra_sels.is_empty() {
            if let Some(promoted) = self.extra_sels.pop() {
                self.sel = promoted;
                self.normalize_extra_sels();
            }
            return true;
        }
        if self.sel.anchor.block != self.sel.head.block || self.text_of(self.sel.head.block).is_none() {
            self.sel = Selection::caret(target);
            return true;
        }
        if hits(self.sel) {
            return false;
        }
        self.extra_sels.push(Selection::caret(target));
        self.normalize_extra_sels();
        self.last_edit = None;
        true
    }

    pub fn select_next_occurrence(&mut self) -> bool {
        if self.composition.is_some() {
            self.finish_composition();
        }
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        if self.sel.is_collapsed() && self.extra_sels.is_empty() {
            let p = self.sel.head;
            let Some(t) = self.text_of(p.block) else { return false };
            if t.is_empty() {
                return false;
            }
            let mut r = if p.offset < t.len() {
                word_at(&t.text, p.offset)
            } else {
                p.offset..p.offset
            };
            if (r.is_empty() || t.text[r.clone()].trim().is_empty()) && p.offset > 0 {
                let prev = prev_grapheme(&t.text, p.offset);
                let alt = word_at(&t.text, prev);
                if !alt.is_empty() && !t.text[alt.clone()].trim().is_empty() {
                    r = alt;
                }
            }
            if r.is_empty() {
                return false;
            }
            self.sel = Selection { anchor: Pos::new(p.block, r.start), head: Pos::new(p.block, r.end) };
            return true;
        }
        let seed_sel = if !self.sel.is_collapsed() && self.sel.anchor.block == self.sel.head.block {
            self.sel
        } else if let Some(&s) = self.extra_sels.iter().find(|s| !s.is_collapsed() && s.anchor.block == s.head.block) {
            s
        } else {
            return false;
        };
        let lo = seed_sel.anchor.offset.min(seed_sel.head.offset);
        let hi = seed_sel.anchor.offset.max(seed_sel.head.offset);
        let Some(needle) = self.text_of(seed_sel.head.block).and_then(|t| t.text.get(lo..hi)).map(str::to_string) else {
            return false;
        };
        if needle.is_empty() {
            return false;
        }
        let us = self.units();
        let idx = unit_positions(&us);
        let Some(&seed_ui) = idx.get(&seed_sel.head.block) else { return false };
        let seed_scope = us[seed_ui].scope;
        let include_title = seed_sel.head.block == TITLE;
        let existing: Vec<(usize, usize, usize)> = self
            .all_selections()
            .into_iter()
            .filter_map(|s| {
                let &ui = idx.get(&s.head.block)?;
                Some((ui, s.anchor.offset.min(s.head.offset), s.anchor.offset.max(s.head.offset)))
            })
            .collect();
        let mut matches: Vec<(usize, usize, usize)> = vec![];
        for (ui, u) in us.iter().enumerate() {
            if !u.text || u.scope != seed_scope || (u.id == TITLE && !include_title) {
                continue;
            }
            let Some(t) = self.text_of(u.id) else { continue };
            let boundaries: std::collections::HashSet<usize> = unicode_segmentation::UnicodeSegmentation::grapheme_indices(t.text.as_str(), true)
                .map(|(idx, _)| idx)
                .chain(std::iter::once(t.text.len()))
                .collect();
            let mut from = 0usize;
            while let Some(rel) = t.text[from..].find(&needle) {
                let start = from + rel;
                let end = start + needle.len();
                let on_grapheme = boundaries.contains(&start) && boundaries.contains(&end);
                let overlaps = existing
                    .iter()
                    .any(|&(eui, elo, ehi)| !Self::ranges_disjoint((eui, elo), (eui, ehi), (ui, start), (ui, end)));
                if on_grapheme && !overlaps {
                    matches.push((ui, start, end));
                    from = end;
                } else {
                    from = t.text.ceil_char_boundary(start + 1);
                }
            }
        }
        if matches.is_empty() {
            return false;
        }
        let chosen = matches
            .iter()
            .copied()
            .find(|&(ui, start, _)| (ui, start) >= (seed_ui, hi))
            .unwrap_or(matches[0]);
        let b = us[chosen.0].id;
        self.extra_sels.push(Selection { anchor: Pos::new(b, chosen.1), head: Pos::new(b, chosen.2) });
        self.normalize_extra_sels();
        self.last_edit = None;
        true
    }

    pub fn set_column_selection(&mut self, anchor_block: BlockId, head_block: BlockId, col_range: Range<usize>) -> bool {
        if self.composition.is_some() {
            self.finish_composition();
        }
        let us = self.units();
        let Some(ai) = self.unit_index(&us, anchor_block) else { return false };
        let Some(hi) = self.unit_index(&us, head_block) else { return false };
        let scope = us[ai].scope;
        let (lo_i, hi_i) = if ai <= hi { (ai, hi) } else { (hi, ai) };
        let mut sels = Vec::new();
        for u in &us[lo_i..=hi_i] {
            if !u.text || u.scope != scope {
                continue;
            }
            let Some(t) = self.text_of(u.id) else { continue };
            let mut bounds: Vec<usize> = t.text.grapheme_indices(true).map(|(i, _)| i).collect();
            bounds.push(t.len());
            let max_col = bounds.len() - 1;
            let a = bounds[col_range.start.min(max_col)];
            let b = bounds[col_range.end.min(max_col)];
            sels.push(Selection { anchor: Pos::new(u.id, a), head: Pos::new(u.id, b) });
        }
        if sels.is_empty() {
            return false;
        }
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        let primary = if ai <= hi { *sels.last().unwrap() } else { sels[0] };
        let extra: Vec<Selection> = sels.into_iter().filter(|s| *s != primary).collect();
        self.sel = primary;
        self.extra_sels = extra;
        self.normalize_extra_sels();
        true
    }

    pub fn set_multi_selections(&mut self, primary: Selection, extra: Vec<Selection>) -> bool {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if self.text_of(primary.head.block).is_none() {
            return false;
        }
        self.block_sel = None;
        self.cell_sel = None;
        self.pending_marks = None;
        self.sel = primary;
        self.extra_sels = extra;
        self.normalize_extra_sels();
        true
    }

    fn apply_multi_edits(&mut self, kind: EditKind, specs: Vec<(Selection, bool, Range<usize>, String)>) {
        if specs.is_empty() {
            return;
        }
        let hint_ids: Vec<BlockId> = specs.iter().map(|(s, ..)| s.head.block).collect();
        self.hinted(&hint_ids, None, |me| {
            me.checkpoint(kind);
            me.pending_marks = None;
            let us = me.units();
            let idx = unit_positions(&us);
            let mut by_block: Vec<(usize, BlockId, Vec<(usize, usize, String, bool)>)> = vec![];
            for (sel, is_primary, range, replacement) in specs {
                let id = sel.head.block;
                let Some(&ui) = idx.get(&id) else { continue };
                match by_block.iter_mut().find(|(_, b, _)| *b == id) {
                    Some((_, _, list)) => list.push((range.start, range.end, replacement, is_primary)),
                    None => by_block.push((ui, id, vec![(range.start, range.end, replacement, is_primary)])),
                }
            }
            by_block.sort_by_key(|(ui, _, _)| *ui);
            let mut next_primary = me.sel;
            let mut next_extra = Vec::new();
            for (_, id, mut ops) in by_block {
                ops.sort_by_key(|(lo, hi, _, _)| (*lo, *hi));
                let mut delta: isize = 0;
                let mut prev_orig_end: Option<usize> = None;
                let plain_only = me.is_code(id) || id == TITLE;
                for (orig_lo, orig_hi, repl, is_primary) in ops {
                    if let Some(pe) = prev_orig_end && orig_lo < pe {
                        continue;
                    }
                    prev_orig_end = Some(orig_hi);
                    let cur_lo = (orig_lo as isize + delta).max(0) as usize;
                    let cur_hi = (orig_hi as isize + delta).max(cur_lo as isize) as usize;
                    let marks = if plain_only {
                        Marks::default()
                    } else {
                        me.text_of(id).map(|t| t.marks_at(cur_lo)).unwrap_or_default()
                    };
                    if let Some(t) = me.text_mut(id) {
                        let lo = t.text.floor_char_boundary(cur_lo.min(t.len()));
                        let hi = t.text.floor_char_boundary(cur_hi.min(t.len())).max(lo);
                        t.replace_plain(lo..hi, &repl, marks);
                        let new_off = lo + repl.len();
                        delta += repl.len() as isize - (hi - lo) as isize;
                        let next_sel = Selection::caret(Pos::new(id, new_off));
                        if is_primary {
                            next_primary = next_sel;
                        } else {
                            next_extra.push(next_sel);
                        }
                    }
                }
            }
            me.sel = next_primary;
            me.extra_sels = next_extra;
            me.normalize_extra_sels();
        });
    }

    fn multi_cursors_ordered(&self) -> Vec<(Selection, bool)> {
        let us = self.units();
        let idx = unit_positions(&us);
        let mut all = Vec::with_capacity(self.extra_sels.len() + 1);
        all.push((self.sel, true));
        for &s in &self.extra_sels {
            all.push((s, false));
        }
        all.sort_by_key(|(s, primary)| {
            let ui = idx.get(&s.head.block).copied().unwrap_or(usize::MAX);
            (ui, s.anchor.offset.min(s.head.offset), s.anchor.offset.max(s.head.offset), !*primary)
        });
        all
    }

    fn multi_insert_text(&mut self, s: &str) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.insert_text(s);
            return;
        }
        let specs: Vec<_> = self
            .multi_cursors_ordered()
            .into_iter()
            .map(|(sel, primary)| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                let text = if sel.head.block == TITLE { s.replace('\n', "") } else { s.to_string() };
                (sel, primary, lo..hi, text)
            })
            .collect();
        self.apply_multi_edits(EditKind::Typing, specs);
    }

    fn multi_backspace(&mut self) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.backspace();
            return;
        }
        let mut any = false;
        let specs: Vec<_> = self
            .multi_cursors_ordered()
            .into_iter()
            .map(|(sel, primary)| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                let r = if lo < hi {
                    any = true;
                    lo..hi
                } else if lo > 0
                    && let Some(t) = self.text_of(sel.head.block)
                {
                    let start = prev_grapheme(&t.text, lo);
                    any |= start < lo;
                    start..lo
                } else {
                    lo..lo
                };
                (sel, primary, r, String::new())
            })
            .collect();
        if any {
            self.apply_multi_edits(EditKind::Delete, specs);
        }
    }

    pub fn delete_word_forward(&mut self) {
        if self.composition.is_some() {
            self.finish_composition();
        }
        if !self.extra_sels.is_empty() {
            self.multi_delete_word_forward();
            return;
        }
        if !self.sel.is_collapsed() {
            self.delete_selection();
            return;
        }
        let h = self.sel.head;
        let text = self.text_of(h.block).map(|t| t.text.clone()).unwrap_or_default();
        if h.offset < text.len() {
            let e = next_word(&text, h.offset);
            self.sel = Selection { anchor: h, head: Pos::new(h.block, e) };
            self.delete_selection();
        } else {
            self.delete_forward();
        }
    }

    fn multi_delete_word_forward(&mut self) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.delete_word_forward();
            return;
        }
        let mut any = false;
        let specs: Vec<_> = self
            .multi_cursors_ordered()
            .into_iter()
            .map(|(sel, primary)| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                let r = if lo < hi {
                    any = true;
                    lo..hi
                } else if let Some(t) = self.text_of(sel.head.block)
                    && lo < t.len()
                {
                    let end = next_word(&t.text, lo);
                    any |= end > lo;
                    lo..end
                } else {
                    lo..lo
                };
                (sel, primary, r, String::new())
            })
            .collect();
        if any {
            self.apply_multi_edits(EditKind::Delete, specs);
        }
    }

    fn multi_delete_forward(&mut self) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.delete_forward();
            return;
        }
        let mut any = false;
        let specs: Vec<_> = self
            .multi_cursors_ordered()
            .into_iter()
            .map(|(sel, primary)| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                let r = if lo < hi {
                    any = true;
                    lo..hi
                } else if let Some(t) = self.text_of(sel.head.block)
                    && lo < t.len()
                {
                    let end = next_grapheme(&t.text, lo);
                    any |= end > lo;
                    lo..end
                } else {
                    lo..lo
                };
                (sel, primary, r, String::new())
            })
            .collect();
        if any {
            self.apply_multi_edits(EditKind::Delete, specs);
        }
    }

    fn multi_delete_selections(&mut self) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.delete_selection();
            return;
        }
        let mut any = false;
        let specs: Vec<_> = self
            .multi_cursors_ordered()
            .into_iter()
            .map(|(sel, primary)| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                if lo < hi { any = true; }
                (sel, primary, lo..hi, String::new())
            })
            .collect();
        if any {
            self.apply_multi_edits(EditKind::Other, specs);
        }
    }

    fn multi_paste_text(&mut self, s: &str) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.paste_text(s);
            return;
        }
        let all = self.multi_cursors_ordered();
        let lines: Vec<&str> = s.split('\n').collect();
        let distribute = lines.len() == all.len();
        let specs: Vec<_> = all
            .into_iter()
            .enumerate()
            .map(|(i, (sel, primary))| {
                let lo = sel.anchor.offset.min(sel.head.offset);
                let hi = sel.anchor.offset.max(sel.head.offset);
                let piece = if distribute { lines[i] } else { s };
                let text = if sel.head.block == TITLE { piece.replace(['\r', '\n'], "") } else { piece.to_string() };
                (sel, primary, lo..hi, text)
            })
            .collect();
        self.break_coalescing();
        self.apply_multi_edits(EditKind::Other, specs);
        self.break_coalescing();
    }

    fn multi_enter(&mut self) {
        self.normalize_extra_sels();
        if self.extra_sels.is_empty() {
            self.enter();
            return;
        }
        let all = self.multi_cursors_ordered();
        if all.iter().all(|(s, _)| self.is_code(s.head.block)) {
            let specs: Vec<_> = all
                .into_iter()
                .map(|(sel, primary)| {
                    let lo = sel.anchor.offset.min(sel.head.offset);
                    let hi = sel.anchor.offset.max(sel.head.offset);
                    let indent = self
                        .text_of(sel.head.block)
                        .map(|t| {
                            let before = &t.text[..lo.min(t.len())];
                            let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
                            line.chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>()
                        })
                        .unwrap_or_default();
                    (sel, primary, lo..hi, format!("\n{indent}"))
                })
                .collect();
            self.break_coalescing();
            self.apply_multi_edits(EditKind::Other, specs);
            self.break_coalescing();
            return;
        }
        self.checkpoint(EditKind::Other);
        self.break_coalescing();
        self.pending_marks = None;
        let mut next_primary: Option<Selection> = None;
        let mut next_extra: Vec<Selection> = Vec::new();
        let shift_recorded = |block_id: BlockId, delta: isize, next_primary: &mut Option<Selection>, next_extra: &mut [Selection]| {
            let apply = |s: &mut Selection| {
                if s.anchor.block == block_id {
                    s.anchor.offset = (s.anchor.offset as isize + delta).max(0) as usize;
                }
                if s.head.block == block_id {
                    s.head.offset = (s.head.offset as isize + delta).max(0) as usize;
                }
            };
            if let Some(p) = next_primary {
                apply(p);
            }
            for s in next_extra.iter_mut() {
                apply(s);
            }
        };
        for (sel, primary) in all.into_iter().rev() {
            let id = sel.head.block;
            let lo = sel.anchor.offset.min(sel.head.offset);
            let hi = sel.anchor.offset.max(sel.head.offset);
            if id == TITLE {
                if lo < hi {
                    self.doc.title.delete_range(lo..hi);
                    shift_recorded(TITLE, -((hi - lo) as isize), &mut next_primary, &mut next_extra);
                }
                let next_sel = Selection::caret(Pos::new(TITLE, lo));
                if primary { next_primary = Some(next_sel); } else { next_extra.push(next_sel); }
                continue;
            }
            let Some(block) = self.block(id).cloned() else { continue };
            if matches!(block.kind, BlockKind::Code { .. }) {
                if let Some(t) = self.text_mut(id) {
                    if lo < hi { t.delete_range(lo..hi); }
                    t.insert_plain(lo, "\n", Marks::default());
                    shift_recorded(id, 1isize - (hi - lo) as isize, &mut next_primary, &mut next_extra);
                }
                let next_sel = Selection::caret(Pos::new(id, lo + 1));
                if primary { next_primary = Some(next_sel); } else { next_extra.push(next_sel); }
                continue;
            }
            if let Some(t) = self.text_mut(id) && lo < hi {
                t.delete_range(lo..hi);
            }
            let tail = self.text_mut(id).unwrap().split_off(lo);
            let new_kind = match &block.kind {
                BlockKind::Heading { level, .. } if block.folded => BlockKind::Heading { level: *level, seq_auto: false },
                BlockKind::Heading { .. } => BlockKind::Text,
                BlockKind::Ordered { .. } => BlockKind::Ordered { seq: None },
                BlockKind::Todo { .. } => BlockKind::Todo { done: false },
                k => k.clone(),
            };
            let mut nb = Block::new(
                if tail.is_empty() { new_kind } else { block.kind.clone().reset_for_split() },
                tail,
            );
            nb.align = block.align;
            let nid = nb.id;
            let has_kids = !block.children.is_empty() && !block.folded;
            if has_kids {
                self.block_mut(id).unwrap().children.insert(0, nb);
            } else {
                let after = self.fold_end(id);
                self.insert_after(after, nb);
            }
            let next_sel = Selection::caret(Pos::new(nid, 0));
            if primary { next_primary = Some(next_sel); } else { next_extra.push(next_sel); }
        }
        self.normalize();
        if let Some(p) = next_primary {
            self.sel = p;
        }
        self.extra_sels = next_extra;
        self.fix_selection();
    }

    fn step_sel_horizontal(&self, sel: Selection, right: bool, word: bool, extend: bool, us: &[Unit]) -> Selection {
        if !extend && !sel.is_collapsed() {
            let (a, b) = self.ordered_sel_in(sel, us);
            return Selection::caret(if right { b } else { a });
        }
        let h = sel.head;
        let Some(i) = self.unit_index(us, h.block) else { return sel };
        let stay_in_block = extend && !self.extra_sels.is_empty();
        let next_pos = if us[i].text {
            let text = self.text_of(h.block).map(|t| t.text.as_str()).unwrap_or("");
            if right && h.offset < text.len() {
                let o = if word { next_word(text, h.offset) } else { next_grapheme(text, h.offset) };
                Pos::new(h.block, o)
            } else if !right && h.offset > 0 {
                let o = if word { prev_word(text, h.offset) } else { prev_grapheme(text, h.offset) };
                Pos::new(h.block, o)
            } else if stay_in_block {
                h
            } else if right {
                match us.get(i + 1) {
                    Some(n) if (!extend || n.scope == us[i].scope) && (n.text || self.extra_sels.is_empty()) => Pos::new(n.id, 0),
                    _ => h,
                }
            } else if i > 0 {
                let p = us[i - 1];
                if (!extend || p.scope == us[i].scope) && (p.text || self.extra_sels.is_empty()) {
                    Pos::new(p.id, self.len_of(p.id))
                } else {
                    h
                }
            } else {
                h
            }
        } else if right {
            us.get(i + 1).filter(|n| !extend || n.scope == us[i].scope).map_or(h, |n| Pos::new(n.id, 0))
        } else if i > 0 {
            let p = us[i - 1];
            if !extend || p.scope == us[i].scope {
                Pos::new(p.id, self.len_of(p.id))
            } else {
                h
            }
        } else {
            h
        };
        if extend {
            Selection { anchor: sel.anchor, head: next_pos }
        } else {
            Selection::caret(next_pos)
        }
    }

    fn step_sel_vertical(&self, sel: Selection, down: bool, extend: bool, us: &[Unit]) -> Selection {
        let h = sel.head;
        let Some(i) = self.unit_index(us, h.block) else { return sel };
        let stay_in_block = extend && !self.extra_sels.is_empty();
        if let Some(t) = self.text_of(h.block) {
            let line_start = t.text[..h.offset.min(t.len())].rfind('\n').map_or(0, |k| k + 1);
            let col = t.text[line_start..h.offset.min(t.len())].graphemes(true).count();
            let line_end = t.text[h.offset.min(t.len())..].find('\n').map_or(t.len(), |k| h.offset.min(t.len()) + k);
            let offset_at_col = |s: &str, start: usize, end: usize, target_col: usize| {
                s[start..end].grapheme_indices(true).nth(target_col).map_or(end, |(k, _)| start + k)
            };
            if !down && line_start > 0 {
                let prev_end = line_start - 1;
                let prev_start = t.text[..prev_end].rfind('\n').map_or(0, |k| k + 1);
                let next = Pos::new(h.block, offset_at_col(&t.text, prev_start, prev_end, col));
                return if extend { Selection { anchor: sel.anchor, head: next } } else { Selection::caret(next) };
            }
            if down && line_end < t.len() {
                let next_start = line_end + 1;
                let next_end = t.text[next_start..].find('\n').map_or(t.len(), |k| next_start + k);
                let next = Pos::new(h.block, offset_at_col(&t.text, next_start, next_end, col));
                return if extend { Selection { anchor: sel.anchor, head: next } } else { Selection::caret(next) };
            }
            if stay_in_block {
                let edge = if down { t.len() } else { 0 };
                return Selection { anchor: sel.anchor, head: Pos::new(h.block, edge) };
            }
            let next_unit = if down {
                us[i + 1..].iter().find(|u| u.text && u.scope == us[i].scope)
            } else {
                us[..i].iter().rev().find(|u| u.text && u.scope == us[i].scope)
            };
            let next = match next_unit {
                Some(u) => {
                    let nt = self.text_of(u.id).map(|x| x.text.as_str()).unwrap_or("");
                    let (ls, le) = if down {
                        (0, nt.find('\n').unwrap_or(nt.len()))
                    } else {
                        (nt.rfind('\n').map_or(0, |k| k + 1), nt.len())
                    };
                    Pos::new(u.id, offset_at_col(nt, ls, le, col))
                }
                None => Pos::new(h.block, if down { t.len() } else { 0 }),
            };
            return if extend { Selection { anchor: sel.anchor, head: next } } else { Selection::caret(next) };
        }
        sel
    }

    pub fn move_left(&mut self, extend: bool) {
        self.move_horizontal(false, false, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        self.move_horizontal(true, false, extend);
    }

    pub fn move_horizontal(&mut self, right: bool, word: bool, extend: bool) {
        self.pending_marks = None;
        self.last_edit = None;
        let us = self.units();
        self.sel = self.step_sel_horizontal(self.sel, right, word, extend, &us);
        if !self.extra_sels.is_empty() {
            let moved: Vec<Selection> = self
                .extra_sels
                .iter()
                .map(|&s| self.step_sel_horizontal(s, right, word, extend, &us))
                .collect();
            self.extra_sels = moved;
            self.normalize_extra_sels();
        }
    }

    pub fn move_up(&mut self, extend: bool) {
        self.move_vertical(false, extend);
    }

    pub fn move_down(&mut self, extend: bool) {
        self.move_vertical(true, extend);
    }

    fn move_vertical(&mut self, down: bool, extend: bool) {
        self.pending_marks = None;
        self.last_edit = None;
        let us = self.units();
        self.sel = self.step_sel_vertical(self.sel, down, extend, &us);
        if !self.extra_sels.is_empty() {
            let moved: Vec<Selection> = self
                .extra_sels
                .iter()
                .map(|&s| self.step_sel_vertical(s, down, extend, &us))
                .collect();
            self.extra_sels = moved;
            self.normalize_extra_sels();
        }
    }

    pub fn pick_format(&self) -> Option<CopiedFormat> {
        let sample_at = |t: &RichText, off: usize| -> Marks {
            if t.is_empty() {
                return Marks::default();
            }
            let at = if off < t.len() { off } else { prev_grapheme(&t.text, off) };
            t.spans()
                .find(|(r, _)| r.start <= at && at < r.end)
                .map(|(_, m)| m.clone())
                .unwrap_or_else(|| t.marks_at(off))
        };
        if self.in_block_mode() || self.cell_sel.is_some() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            let id = ids
                .into_iter()
                .find(|&id| id != TITLE && !self.is_code(id) && !self.is_hidden(id) && self.block(id).is_some_and(|b| b.kind.has_text()))?;
            let b = self.block(id)?;
            let marks = sample_at(&b.text, 0);
            return Some(CopiedFormat::from_marks(&marks, PaintedBlockKind::from_block_kind(&b.kind)));
        }
        if !self.sel.is_collapsed() {
            let (s, e) = self.ordered();
            if s.block == e.block {
                if s.block == TITLE || self.is_code(s.block) || self.is_hidden(s.block) {
                    return None;
                }
                let b = self.block(s.block)?;
                if !b.kind.has_text() {
                    return None;
                }
                let whole = !b.text.is_empty() && s.offset == 0 && e.offset == b.text.len();
                let marks = sample_at(&b.text, s.offset);
                let block_kind = whole.then(|| PaintedBlockKind::from_block_kind(&b.kind)).flatten();
                return Some(CopiedFormat::from_marks(&marks, block_kind));
            }
            let ranges = self.selected_text_ranges();
            if let Some((id, r)) = ranges.first() {
                let b = self.block(*id)?;
                let whole = r.start == 0 && r.end == b.text.len();
                let marks = sample_at(&b.text, r.start);
                let block_kind = whole.then(|| PaintedBlockKind::from_block_kind(&b.kind)).flatten();
                return Some(CopiedFormat::from_marks(&marks, block_kind));
            }
            let id = self
                .selected_blocks()
                .into_iter()
                .find(|&id| id != TITLE && !self.is_code(id) && !self.is_hidden(id) && self.block(id).is_some_and(|b| b.kind.has_text()))?;
            let b = self.block(id)?;
            return Some(CopiedFormat::from_marks(&sample_at(&b.text, 0), PaintedBlockKind::from_block_kind(&b.kind)));
        }
        let p = self.sel.head;
        if p.block == TITLE || self.is_code(p.block) || self.is_hidden(p.block) {
            return None;
        }
        let b = self.block(p.block)?;
        if !b.kind.has_text() {
            return None;
        }
        let marks = self.pending_marks.clone().unwrap_or_else(|| sample_at(&b.text, p.offset));
        Some(CopiedFormat::from_marks(&marks, None))
    }

    pub fn paint_format(&mut self, fmt: &CopiedFormat) -> bool {
        if self.composition.is_some() {
            self.finish_composition();
        }
        let mut ranges: Vec<(BlockId, Range<usize>)> = vec![];
        let mut kind_blocks: Vec<BlockId> = vec![];
        if self.in_block_mode() || self.cell_sel.is_some() {
            let ids = if self.cell_sel.is_some() { self.cell_text_blocks() } else { self.text_blocks_in(&self.block_sel_ids()) };
            for id in ids {
                if id == TITLE || self.is_code(id) || self.is_hidden(id) {
                    continue;
                }
                let Some(b) = self.block(id) else { continue };
                if !b.kind.has_text() {
                    continue;
                }
                if !kind_blocks.contains(&id) {
                    kind_blocks.push(id);
                }
                if !b.text.is_empty() {
                    ranges.push((id, 0..b.text.len()));
                }
            }
        } else if !self.sel.is_collapsed() || self.extra_sels.iter().any(|s| !s.is_collapsed()) {
            ranges = self.selected_text_ranges();
            for (id, _) in &ranges {
                if !kind_blocks.contains(id) {
                    kind_blocks.push(*id);
                }
            }
            if self.extra_sels.is_empty() && self.sel.anchor.block != self.sel.head.block {
                for id in self.selected_blocks() {
                    if id != TITLE && !self.is_code(id) && !self.is_hidden(id) && self.block(id).is_some_and(|b| b.kind.has_text()) && !kind_blocks.contains(&id) {
                        kind_blocks.push(id);
                    }
                }
            }
        } else {
            for sel in self.all_selections() {
                let p = sel.head;
                if p.block == TITLE || self.is_code(p.block) || self.is_hidden(p.block) {
                    continue;
                }
                let Some(b) = self.block(p.block) else { continue };
                if !b.kind.has_text() {
                    continue;
                }
                if !kind_blocks.contains(&p.block) {
                    kind_blocks.push(p.block);
                }
                if !b.text.is_empty() {
                    let probe = if p.offset < b.text.len() { p.offset } else { prev_grapheme(&b.text.text, p.offset) };
                    let mut w = word_at(&b.text.text, probe);
                    if (w.is_empty() || b.text.text[w.clone()].trim().is_empty()) && p.offset > 0 {
                        let prev = prev_grapheme(&b.text.text, p.offset);
                        let alt = word_at(&b.text.text, prev);
                        if !alt.is_empty() && !b.text.text[alt.clone()].trim().is_empty() {
                            w = alt;
                        }
                    }
                    if w.start < w.end && !ranges.iter().any(|(bid, r)| *bid == p.block && r.start < w.end && w.start < r.end) {
                        ranges.push((p.block, w));
                    }
                }
            }
        }
        let kind_targets: Vec<BlockId> = match fmt.block_kind {
            Some(pk) => kind_blocks
                .into_iter()
                .filter(|&id| self.kind_of(id).is_some_and(|k| k.nests() && !pk.matches_block_kind(k)))
                .collect(),
            None => vec![],
        };
        let inline_changes = ranges.iter().any(|(id, r)| {
            self.text_of(*id).is_some_and(|t| {
                t.spans().any(|(sr, m)| sr.start < r.end && sr.end > r.start && !fmt.matches_marks(m))
            })
        });
        if kind_targets.is_empty() && !inline_changes {
            return false;
        }
        if kind_targets.is_empty() && ranges.len() == 1 && self.extra_sels.is_empty() {
            let (id, r) = ranges.into_iter().next().unwrap();
            let before = self.block_text_flags(id);
            self.checkpoint_text_block(EditKind::Other, id);
            self.break_coalescing();
            self.text_mut(id).unwrap().update_marks(r, |m| fmt.apply_to_marks(m));
            self.finish_text_edit(id, before, true);
            return true;
        }
        let mut hint_ids = kind_targets.clone();
        for (id, _) in &ranges {
            if !hint_ids.contains(id) {
                hint_ids.push(*id);
            }
        }
        self.hinted(&hint_ids, None, |me| {
            me.checkpoint(EditKind::Other);
            me.break_coalescing();
            if let Some(pk) = fmt.block_kind {
                let target_kind = pk.to_block_kind();
                for id in &kind_targets {
                    if let Some(b) = me.block_mut(*id) && b.kind.nests() {
                        let switched_heading = matches!(b.kind, BlockKind::Heading { .. }) != matches!(target_kind, BlockKind::Heading { .. });
                        b.kind = target_kind.clone();
                        if switched_heading || (!matches!(b.kind, BlockKind::Heading { .. }) && b.children.is_empty()) {
                            b.folded = false;
                        }
                    }
                }
            }
            for (id, r) in ranges {
                if let Some(t) = me.text_mut(id) {
                    t.update_marks(r, |m| fmt.apply_to_marks(m));
                }
            }
            if !kind_targets.is_empty() {
                me.normalize();
                me.fix_selection();
            }
        });
        true
    }

    #[cfg(any(test, debug_assertions))]
    pub fn check_invariants(&self) {
        fn check_rt(t: &RichText, at: &str) {
            let mut off = 0usize;
            for (i, r) in t.runs.iter().enumerate() {
                assert!(r.len > 0, "{at}: zero-length run {i}");
                off += r.len;
                assert!(off <= t.text.len() && t.text.is_char_boundary(off), "{at}: run {i} off char boundary");
                if r.marks.inline.is_some() {
                    assert!(t.text[off - r.len..off].chars().all(|c| c == '\u{FFFC}'), "{at}: inline run {i} holds non-object text");
                }
                if i > 0 {
                    assert!(t.runs[i - 1].marks != r.marks, "{at}: adjacent runs {} and {i} share marks", i - 1);
                }
            }
            assert_eq!(off, t.text.len(), "{at}: run sum {off} != text len {}", t.text.len());
        }
        fn check_blocks(blocks: &[Block], parent: Option<&BlockKind>, ids: &mut HashSet<BlockId>) {
            for b in blocks {
                let at = format!("block {:?}", b.id);
                assert!(ids.insert(b.id), "{at}: duplicate block id");
                check_rt(&b.text, &at);
                let in_grid = matches!(parent, Some(BlockKind::Grid));
                assert_eq!(matches!(b.kind, BlockKind::Column { .. }), in_grid, "{at}: column/grid mismatch");
                if matches!(b.kind, BlockKind::Grid | BlockKind::Column { .. }) {
                    assert!(!b.children.is_empty(), "{at}: empty grid or column");
                }
                if matches!(b.kind, BlockKind::Code { .. }) {
                    assert!(b.text.runs.iter().all(|r| r.marks == Marks::default()), "{at}: styled or inline run in code block");
                }
                if !b.children.is_empty() {
                    assert!(b.kind.nests() || b.kind.is_container(), "{at}: non-nesting block holds children");
                }
                if let BlockKind::Table(t) = &b.kind {
                    for (_, _, cell) in t.cells() {
                        assert!(!cell.blocks.is_empty(), "{at}: empty table cell");
                        check_blocks(&cell.blocks, None, ids);
                    }
                }
                check_blocks(&b.children, Some(&b.kind), ids);
            }
        }
        fn check_comment_integrity(doc: &Document, label: &str) {
            let known: HashSet<&str> = doc.comments.iter().map(|t| t.id.as_str()).collect();
            assert_eq!(known.len(), doc.comments.len(), "{label}: duplicate comment thread id");
            for t in &doc.comments {
                assert!(!t.replies.is_empty(), "{label}: thread {} has no replies", t.id);
            }
            for id in crate::comments::anchored(doc) {
                assert!(known.contains(id.as_str()), "{label}: dangling comment anchor {id}");
            }
        }

        assert!(!self.doc.blocks.is_empty(), "document has no blocks");
        check_rt(&self.doc.title, "title");
        let mut ids = HashSet::default();
        check_blocks(&self.doc.blocks, None, &mut ids);
        check_comment_integrity(&self.doc, "doc");

        let idx = path_index(&self.doc.blocks);
        assert_eq!(idx.len(), ids.len(), "path_index size mismatch");
        for (&id, p) in &idx {
            assert_eq!(block_at(&self.doc.blocks, p).map(|b| b.id), Some(id), "path_index target mismatch for {id:?}");
            if let Some(found) = self.places.borrow().find(&self.doc.blocks, id) {
                assert_eq!(found, *p, "cached places path diverges for {id:?}");
            }
        }

        let us = self.units();
        let unit_ix: HashMap<BlockId, usize> = unit_positions(&us);
        if let Some(bs) = self.block_sel {
            for id in [bs.anchor, bs.head] {
                assert!(ids.contains(&id) && !self.is_hidden(id), "block_sel {id:?} missing or hidden");
            }
            assert!(self.extra_sels.is_empty(), "extra_sels must be empty in block_sel mode");
        } else {
            for p in [self.sel.anchor, self.sel.head] {
                let u = us.iter().find(|u| u.id == p.block).unwrap_or_else(|| panic!("selection end {p:?} not in units"));
                match self.text_of(p.block) {
                    Some(t) => assert!(p.offset <= t.len() && t.text.is_char_boundary(p.offset), "selection {p:?} off char boundary"),
                    None => assert!(!u.text, "text unit {p:?} has no text"),
                }
            }
            if self.cell_sel.is_none() {
                let scope = |id| us.iter().find(|u| u.id == id).map(|u| u.scope);
                assert_eq!(scope(self.sel.anchor.block), scope(self.sel.head.block), "selection crosses table boundary");
            }
            if self.cell_sel.is_none() && !self.extra_sels.is_empty() {
                assert_eq!(self.sel.anchor.block, self.sel.head.block, "primary selection must be intra-block with extra_sels");
                assert!(self.text_of(self.sel.head.block).is_some(), "primary selection must be on text block with extra_sels");
                let mut prev_extra: Option<((usize, usize), (usize, usize))> = None;
                for &s in &self.extra_sels {
                    assert_eq!(s.anchor.block, s.head.block, "extra_sel must be intra-block");
                    let ui = *unit_ix.get(&s.head.block).unwrap_or_else(|| panic!("extra_sel {:?} not in units", s));
                    let t = self.text_of(s.head.block).expect("extra_sel block must have text");
                    assert!(s.anchor.offset <= t.len() && t.text.is_char_boundary(s.anchor.offset));
                    assert!(s.head.offset <= t.len() && t.text.is_char_boundary(s.head.offset));
                    let lo = (ui, s.anchor.offset.min(s.head.offset));
                    let hi = (ui, s.anchor.offset.max(s.head.offset));
                    if let Some((plo, phi)) = prev_extra {
                        assert!(plo < lo || (plo == lo && phi < hi), "extra_sels not strictly sorted");
                        assert!(Self::ranges_disjoint(plo, phi, lo, hi), "extra_sels overlap");
                    }
                    prev_extra = Some((lo, hi));
                }
                let pui = unit_ix[&self.sel.head.block];
                let plo = (pui, self.sel.anchor.offset.min(self.sel.head.offset));
                let phi = (pui, self.sel.anchor.offset.max(self.sel.head.offset));
                for &s in &self.extra_sels {
                    let ui = unit_ix[&s.head.block];
                    let lo = (ui, s.anchor.offset.min(s.head.offset));
                    let hi = (ui, s.anchor.offset.max(s.head.offset));
                    assert!(Self::ranges_disjoint(plo, phi, lo, hi), "primary and extra_sel overlap");
                }
            }
        }

        assert_eq!(self.undo_bytes, self.undo.iter().map(HistoryEntry::bytes).sum::<usize>(), "undo_bytes drifted");
        assert!(self.display_gen.wrapping_sub(self.dirty_text_base) < (1u64 << 63), "dirty_text_base ahead of display_gen");
        assert!(self.dirty_text_log.len() <= 64, "dirty_text_log exceeded cap");
        let mut prev_g = self.dirty_text_base;
        for &(g, _) in &self.dirty_text_log {
            assert!(g.wrapping_sub(prev_g) > 0 && g.wrapping_sub(prev_g) < (1u64 << 63), "dirty_text_log not strictly increasing");
            assert!(self.display_gen.wrapping_sub(g) < (1u64 << 63), "dirty_text_log entry ahead of display_gen");
            prev_g = g;
        }
        assert_eq!(self.dirty_text_log_since(self.display_gen), Some(&[][..]), "dirty_text_log_since(display_gen) not empty");

        match &self.composition {
            Some(comp) => {
                assert!(self.block_sel.is_none(), "block_sel active during composition");
                assert!(comp.block == TITLE || !self.is_hidden(comp.block), "composition on hidden block");
                let t = self.text_of(comp.block).expect("composition block has no text");
                assert!(comp.range.start <= comp.range.end && comp.range.end <= t.len(), "composition range out of bounds");
                assert!(t.text.is_char_boundary(comp.range.start) && t.text.is_char_boundary(comp.range.end), "composition range off char boundary");
                assert!(comp.orig_range.start <= comp.orig_range.end && comp.orig_range.end <= comp.prev_text.len(), "composition orig_range out of bounds");
                assert!(comp.prev_text.text.is_char_boundary(comp.orig_range.start) && comp.prev_text.text.is_char_boundary(comp.orig_range.end), "composition orig_range off char boundary");
                check_rt(&comp.prev_text, "composition.prev_text");
                if self.is_code(comp.block) {
                    assert!(comp.prev_text.runs.iter().all(|r| r.marks == Marks::default()), "composition.prev_text styled in code block");
                }
                let cd = self.committed_doc();
                assert!(matches!(cd, std::borrow::Cow::Owned(_)), "committed_doc must be Owned during composition");
                let cd_text = if comp.block == TITLE { &cd.title } else { &block_at(&cd.blocks, &idx[&comp.block]).unwrap().text };
                assert_eq!(cd_text, &comp.prev_text, "committed_doc text mismatch");
                check_comment_integrity(cd.as_ref(), "committed_doc");
            }
            None => {
                assert!(matches!(self.committed_doc(), std::borrow::Cow::Borrowed(_)), "committed_doc must borrow when not composing");
            }
        }
    }
}

fn md_boundary(c: Option<char>) -> bool { c.is_none_or(|c| c.is_whitespace() || "，。；：！？、）】》”’".contains(c)) }

fn equation_between(t: &RichText, open: usize, close: usize, delim: &str) -> Option<String> {
    let inner = &t.text[open + delim.len()..close];
    let money = delim == "$" && crate::paste::is_money(inner);
    if money || inner.trim().is_empty()
        || inner.starts_with('$')
        || inner.ends_with('$')
        || inner.contains(EQUATION)
        || t.text[..open].ends_with('$')
        || !md_boundary(t.text[..open].chars().next_back())
        || !md_boundary(t.text[close + delim.len()..].chars().next())
        || t.slice(open..close + delim.len()).runs.iter().any(|r| r.marks.code || r.marks.inline.is_some())
    {
        return None;
    }
    Some(crate::paste::markdown_equation_source(inner))
}

fn equation_around(t: &RichText, offset: usize) -> Option<(Range<usize>, usize, String)> {
    let line = t.text[..offset].rfind('\n').map_or(0, |i| i + 1)..t.text[offset..].find('\n').map_or(t.len(), |i| offset + i);
    ["$$", "$"].into_iter().find_map(|delim| {
        let open = line.start + t.text[line.start..offset].rfind(delim)?;
        let close = offset + t.text[offset..line.end].find(delim)?;
        if open + delim.len() > offset { return None; }
        Some((open..close + delim.len(), open + delim.len(), equation_between(t, open, close, delim)?))
    })
}

fn ascii_marker(prefix: &str) -> String {
    if prefix == "—— " {
        return "- ".into();
    }
    let (fence, rest) = match prefix.strip_prefix("···").or_else(|| prefix.strip_prefix("｀｀｀")) {
        Some(rest) => ("```", rest),
        None => ("", prefix),
    };
    let ascii = |c| match c {
        '＃' => '#',
        '－' => '-',
        '＋' => '+',
        '＊' => '*',
        '＞' => '>',
        '｜' => '|',
        '．' => '.',
        c => c,
    };
    fence.chars().chain(rest.chars().map(ascii)).collect()
}

pub const MAX_COLUMNS: usize = 10;

pub fn picture_rows(images: Vec<Block>, per_row: usize) -> Vec<Block> {
    let per_row = per_row.clamp(2, MAX_COLUMNS);
    if images.len() < 2 || !images.iter().all(|b| matches!(b.kind, BlockKind::Image { .. })) { return images }
    let mut out = vec![];
    let mut rest = images.into_iter().peekable();
    while rest.peek().is_some() {
        let row: Vec<Block> = rest.by_ref().take(per_row).collect();
        if row.len() == 1 { out.extend(row); break }
        let ratio = 1. / row.len() as f32;
        let columns = row.into_iter().map(|mut b| {
            if let BlockKind::Image { width, height, .. } = &mut b.kind { *width = None; *height = None; }
            b.align = crate::model::Align::Left;
            Block::new(BlockKind::Column { ratio }, RichText::default()).with_children(vec![b])
        }).collect();
        out.push(Block::new(BlockKind::Grid, RichText::default()).with_children(columns));
    }
    out
}
pub const MIN_COLUMN_RATIO: f32 = 1. / 24.;

fn drop_empty_columns(cols: &mut Vec<Block>) {
    let ratio = |b: &Block| if let BlockKind::Column { ratio } = b.kind { ratio } else { 0. };
    let total: f32 = cols.iter().map(ratio).sum();
    let gone: f32 = cols.iter().filter(|c| c.children.is_empty()).map(ratio).sum();
    if cols.iter().all(|c| !c.children.is_empty()) {
        return;
    }
    cols.retain(|c| !c.children.is_empty());
    let left = total - gone;
    for c in cols.iter_mut() {
        if let BlockKind::Column { ratio } = &mut c.kind
            && left > 0.
        {
            *ratio /= left;
        }
    }
}

fn prune_after(b: &mut Block, end: Pos, pos: &HashMap<BlockId, usize>) {
    let ei = pos.get(&end.block).copied().unwrap_or(usize::MAX);
    fn walk(list: &mut Vec<Block>, ei: usize, end: Pos, pos: &HashMap<BlockId, usize>) {
        list.retain(|c| pos.get(&c.id).is_none_or(|i| *i <= ei));
        for c in list.iter_mut() {
            if c.id == end.block {
                c.text = c.text.slice(0..end.offset.min(c.text.len()));
            }
            walk(&mut c.children, ei, end, pos);
        }
    }
    walk(&mut b.children, ei, end, pos);
}

impl BlockKind {
    pub fn reset_for_split(self) -> BlockKind {
        match self {
            BlockKind::Ordered { .. } => BlockKind::Ordered { seq: None },
            BlockKind::Todo { .. } => BlockKind::Todo { done: false },
            k => k,
        }
    }
}

#[derive(Clone, Copy)]
struct CopyMarker {
    n: u32,
    depth: usize,
}

impl CopyMarker {
    fn text(self) -> String {
        format!("{}{} ", "  ".repeat(self.depth), ordered_marker(self.n, self.depth))
    }
}

fn copy_markers(blocks: &[Block]) -> HashMap<BlockId, CopyMarker> {
    fn walk(blocks: &[Block], depth: usize, out: &mut HashMap<BlockId, CopyMarker>) {
        let mut n = 0u32;
        for b in blocks {
            if let BlockKind::Ordered { seq } = b.kind {
                n = seq.unwrap_or_else(|| n.saturating_add(1));
                out.insert(b.id, CopyMarker { n, depth });
            } else {
                n = 0;
            }
            walk(&b.children, depth + usize::from(b.kind.nests()), out);
            if let BlockKind::Table(t) = &b.kind {
                for (_, _, cell) in t.cells() {
                    walk(&cell.blocks, 0, out);
                }
            }
        }
    }
    let mut out = HashMap::default();
    walk(blocks, 0, &mut out);
    out
}

fn table_col_align(t: &Table, c: usize) -> Align {
    let of = |r: &Vec<TableCell>| r.get(c).and_then(|x| x.blocks.first()).map(|b| b.align);
    let n = |a| t.rows.iter().filter(|r| of(r) == Some(a)).count();
    let head = t.rows.first().and_then(of).unwrap_or_default();
    [Align::Left, Align::Center, Align::Right]
        .into_iter()
        .fold(head, |best, a| if n(a) > n(best) { a } else { best })
}

fn markdown_pipe_table_from_rows(rows: &[Vec<String>], aligns: &[Align]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let fmt_row = |r: &[String]| {
        let mut cells: Vec<String> = r
            .iter()
            .map(|s| s.replace('\n', "<br>").replace('|', "\\|"))
            .collect();
        cells.resize(cols, String::new());
        format!("| {} |", cells.join(" | "))
    };
    let sep: String = (0..cols)
        .map(|c| match aligns.get(c).copied().unwrap_or(Align::Left) {
            Align::Center => " :---: |",
            Align::Right => " ---: |",
            Align::Left | Align::Justify => " --- |",
        })
        .collect();
    let mut lines = Vec::with_capacity(rows.len() + 1);
    let mut iter = rows.iter();
    match iter.next() {
        Some(r) => lines.push(fmt_row(r)),
        None => lines.push(fmt_row(&[])),
    }
    lines.push(format!("|{sep}"));
    for r in iter {
        lines.push(fmt_row(r));
    }
    lines.join("\n")
}

fn plain_table_text(t: &Table, markers: &HashMap<BlockId, CopyMarker>) -> String {
    let cols = t.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let aligns: Vec<Align> = (0..cols).map(|c| table_col_align(t, c)).collect();
    let rows: Vec<Vec<String>> = t
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    let parts: Vec<String> = cell
                        .blocks
                        .iter()
                        .filter_map(|b| {
                            let s = plain_block_line(b, markers);
                            (!s.is_empty()).then_some(s)
                        })
                        .collect();
                    parts.join("<br>")
                })
                .collect()
        })
        .collect();
    markdown_pipe_table_from_rows(&rows, &aligns)
}

fn plain_block_line(b: &Block, markers: &HashMap<BlockId, CopyMarker>) -> String {
    let mut out = String::new();
    if matches!(b.kind, BlockKind::Ordered { .. }) && let Some(&m) = markers.get(&b.id) {
        out.push_str(&m.text());
    }
    out.push_str(&b.text.plain_text());
    out
}

fn plain_blocks_for_copy(blocks: &[Block], markers: &HashMap<BlockId, CopyMarker>) -> String {
    fn walk(blocks: &[Block], markers: &HashMap<BlockId, CopyMarker>, out: &mut String) {
        for b in blocks {
            if let BlockKind::Table(t) = &b.kind {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&plain_table_text(t, markers));
                continue;
            }
            let line = plain_block_line(b, markers);
            if !line.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&line);
            }
            walk(&b.children, markers, out);
            if let BlockKind::Board(bd) = &b.kind {
                let t = bd.plain_text();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&t);
                }
            }
        }
    }
    let mut out = String::new();
    walk(blocks, markers, &mut out);
    out
}

pub fn ordered_number(siblings: &[Block], index: usize) -> u32 {
    let mut n = 0u32;
    let mut i = index as isize;
    while i >= 0 {
        match siblings[i as usize].kind {
            BlockKind::Ordered { seq } => {
                if let Some(s) = seq {
                    return s.saturating_add(n);
                }
                n += 1;
            }
            _ => break,
        }
        i -= 1;
    }
    n
}

pub fn heading_orders(blocks: &[Block]) -> HashMap<BlockId, String> {
    fn gather<'a>(list: &'a [Block], run: &mut Vec<(BlockId, u8)>, containers: &mut Vec<&'a [Block]>) {
        for b in list {
            match &b.kind {
                BlockKind::Heading { level, seq_auto: true } => run.push((b.id, *level)),
                BlockKind::Callout { .. } | BlockKind::Column { .. } => {
                    containers.push(&b.children);
                    continue;
                }
                BlockKind::Table(t) => t.rows.iter().flatten().for_each(|c| containers.push(&c.blocks)),
                _ => {}
            }
            gather(&b.children, run, containers);
        }
    }
    let mut out = HashMap::default();
    let mut containers = vec![blocks];
    while let Some(list) = containers.pop() {
        let mut run = vec![];
        gather(list, &mut run, &mut containers);
        let mut levels: Vec<u8> = run.iter().map(|r| r.1).collect();
        levels.sort_unstable();
        levels.dedup();
        let mut o: Vec<u32> = vec![];
        for (id, level) in run {
            let d = levels.iter().position(|l| *l == level).unwrap_or(0) + 1;
            if o.len() < d {
                o.resize(d, 1);
            } else {
                o.truncate(d);
                o[d - 1] += 1;
            }
            let s = if d == 1 { format!("{}.", o[0]) } else { o.iter().map(u32::to_string).collect::<Vec<_>>().join(".") };
            out.insert(id, s);
        }
    }
    out
}

pub fn ordered_marker(n: u32, depth: usize) -> String {
    match depth % 3 {
        0 => format!("{n}."),
        1 => format!("{}.", alpha(n)),
        _ => format!("{}.", roman(n)),
    }
}

fn alpha(mut n: u32) -> String {
    let mut s = vec![];
    while n > 0 {
        n -= 1;
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s.iter().rev().collect()
}

fn roman(mut n: u32) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"),
        (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(xml: &str) -> Core {
        Core::new(crate::docxml::parse(xml).unwrap())
    }

    fn xml(c: &Core) -> String {
        crate::docxml::serialize(&c.doc)
    }

    #[test]
    fn word_at_finds_chinese_and_japanese_words() {
        let w = |s: &str, at: &str| { let r = word_at(s, s.find(at).unwrap()); s[r].to_string() };
        assert_eq!(w("这是一段普通文字", "普"), "普通");
        assert_eq!(w("这是一段普通文字", "字"), "文字");
        assert_eq!(w("段落 hello world 这是一段普通文字", "hello"), "hello");
        assert_eq!(w("中文和English混排", "Eng"), "English");
        assert_eq!(w("中文和English混排", "中"), "中文");
        assert_eq!(w("我们今天去图书馆", "今"), "今天");
        assert_eq!(w("安卓里面文本选取确实有较大问题", "选"), "选取");
        assert_eq!(w("选区跟着滚动", "滚"), "滚动");
        assert_eq!(w("日本語を勉強します", "勉"), "勉強");
        assert_eq!(w("文字。下一句", "。"), "。");
        for (s, at) in [("ทุกสองสัปดาห์", "สอง"), ("ພາສາລາວ", "ລາວ"), ("ភាសាខ្មែរ", "ខ្មែរ"), ("မြန်မာစာ", "စာ"), ("中文ทุกสอง", "ทุก")] {
            let i = s.find(at).unwrap();
            let r = word_at(s, i);
            let uax = s.split_word_bound_indices().find(|(j, x)| i >= *j && i < j + x.len()).map(|(j, x)| j..j + x.len()).unwrap();
            assert_eq!(r, uax, "{s}");
        }
    }

    fn id(c: &Core, n: usize) -> BlockId {
        c.units()[n].id
    }

    #[test]
    fn a_deleted_comment_comes_back_where_it_was() {
        let mut c = doc("<title>T</title><p>博士奖学金，三年</p><p>第二段</p>");
        let p = id(&c, 1);
        c.sel = Selection { anchor: Pos::new(p, 0), head: Pos::new(p, "博士奖学金，".len()) };
        let a = c.add_comment("eve", RichText::plain("这里")).unwrap();
        c.sel = Selection { anchor: Pos::new(id(&c, 2), 0), head: Pos::new(id(&c, 2), "第二".len()) };
        let b = c.add_comment("eve", RichText::plain("那里")).unwrap();
        c.reply_comment(&a, "bob", RichText::plain("好"));
        let before = xml(&c);
        let kept = c.comment_snapshot(&a).unwrap();
        assert!(c.delete_comment(&a));
        assert_ne!(xml(&c), before);
        assert!(c.restore_comment(kept));
        assert_eq!(xml(&c), before, "the thread, its replies, its place and its anchor");
        assert_eq!(c.doc.comments.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [a.as_str(), b.as_str()]);
        let r = c.doc.comments[0].replies[1].id.clone();
        let kept = c.comment_snapshot(&a).unwrap();
        assert!(c.delete_reply(&a, &r));
        assert!(c.restore_comment(kept));
        assert_eq!(xml(&c), before);
    }

    #[test]
    fn paragraph_indent_skips_non_body_and_container_paragraphs() {
        let mut c = doc(
            "<title>T</title><h1>h</h1><ul><li>l<p>list child</p></li></ul>\
             <blockquote><p>q</p></blockquote>\
             <callout><p>c</p></callout><pre lang=\"plaintext\"><code>x</code></pre>\
             <table><tr><td><p>cell</p></td></tr></table><p>正文</p>",
        );
        let list_child = c.block_order(false).into_iter().find(|id| c.text_of(*id).is_some_and(|t| t.text == "list child")).unwrap();
        assert!(matches!(c.kind_of(list_child), Some(BlockKind::Text)));
        assert!(!c.para_indent_scope(list_child));
        let body = c.block_order(false).into_iter().last().unwrap();
        for id in c.block_order(false) {
            assert_eq!(c.para_indent_scope(id), id == body);
        }
        assert_eq!(c.indent_all_paragraphs(), 1);
        assert_eq!(xml(&c).matches(PARA_INDENT).count(), 1, "{}", xml(&c));
        assert!(xml(&c).ends_with(&format!("<p>{PARA_INDENT}正文</p>\n")), "{}", xml(&c));
        let mut c = doc("<title>T</title><p><b>粗</b>正文</p>");
        let p = id(&c, 1);
        assert_eq!(c.indent_all_paragraphs(), 1);
        c.sel = Selection::caret(Pos::new(p, PARA_INDENT.len()));
        c.insert_text("新");
        let t = c.text_of(p).unwrap();
        assert_eq!(t.text, format!("{PARA_INDENT}新粗正文"));
        let bold_at = |off: usize| t.spans().find(|(r, _)| r.contains(&off)).is_some_and(|(_, m)| m.bold);
        assert!(bold_at(PARA_INDENT.len()));
        assert!(bold_at(PARA_INDENT.len() + "新".len()));
    }

    #[test]
    fn paragraph_indent_survives_markdown_round_trip() {
        let mut c = doc("<title>T</title><p>第一行</p>");
        assert_eq!(c.indent_all_paragraphs(), 1);
        let saved = crate::markdown::write_file(&c.doc, "", None);
        assert!(saved.contains(&format!("{PARA_INDENT}第一行")), "{saved}");
        let again = crate::markdown::parse_file(&saved, "T", None);
        assert_eq!(again.blocks[0].text.text, format!("{PARA_INDENT}第一行"));
    }

    #[test]
    fn enter_carries_the_first_line_indent() {
        let mut c = doc("<title>T</title><p>\u{3000}\u{3000}一二</p><p>三</p>");
        let p = id(&c, 1);
        c.sel = Selection::caret(Pos::new(p, c.text_of(p).unwrap().text.len()));
        c.enter();
        let n = c.sel.head.block;
        assert_eq!(c.text_of(n).unwrap().text, PARA_INDENT);
        assert_eq!(c.sel.head.offset, PARA_INDENT.len());
        c.insert_text("新");
        assert_eq!(c.text_of(n).unwrap().text, format!("{PARA_INDENT}新"));
        c.sel = Selection::caret(Pos::new(p, PARA_INDENT.len() + "一".len()));
        c.enter();
        assert_eq!(c.text_of(p).unwrap().text, format!("{PARA_INDENT}一"));
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, format!("{PARA_INDENT}二"));
        assert_eq!(c.sel.head.offset, PARA_INDENT.len());
        c.sel = Selection::caret(Pos::new(p, "\u{3000}".len()));
        c.enter();
        assert!(!c.text_of(c.sel.head.block).unwrap().text.starts_with(PARA_INDENT));
        let q = c.doc.blocks.last().unwrap().id;
        c.sel = Selection::caret(Pos::new(q, "三".len()));
        c.enter();
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "");
        assert!(c.undo());
    }

    #[test]
    fn indent_all_paragraphs_is_one_undo_step() {
        let mut c = doc(
            "<title>T</title>\
             <p>一</p>\
             <p>\u{3000}\u{3000}二</p>\
             <h1>标题</h1>\
             <ul><li>列表项<p>列表里的段落</p></li></ul>\
             <blockquote><p>引用</p></blockquote>\
             <callout><p>高亮块</p></callout>\
             <table><tr><td><p>格</p></td></tr></table>\
             <pre lang=\"plaintext\"><code>f()</code></pre>",
        );
        let before = xml(&c);
        assert_eq!(c.para_indent_count(), 2, "只有两句普通正文在范围内");
        c.sel = Selection { anchor: Pos::new(id(&c, 1), 0), head: Pos::new(id(&c, 1), 3) };
        assert_eq!(c.indent_all_paragraphs(), 1, "已缩进的那句不重复补");
        assert_eq!(c.sel, Selection { anchor: Pos::new(id(&c, 1), 0), head: Pos::new(id(&c, 1), 3 + PARA_INDENT.len()) });
        assert_eq!(c.indent_all_paragraphs(), 0);
        let mut texts = vec![];
        c.doc.for_each_block(|b| {
            if !b.text.text.is_empty() {
                texts.push(b.text.text.clone());
            }
        });
        let has = |s: &str| texts.iter().any(|t| t.as_str() == s);
        assert!(has("\u{3000}\u{3000}一"), "{texts:?}");
        assert!(has("\u{3000}\u{3000}二"), "{texts:?}");
        assert!(has("列表项") && has("列表里的段落") && has("引用") && has("高亮块") && has("格"), "{texts:?}");
        assert!(c.undo());
        assert_eq!(xml(&c), before, "一次撤销退回全文缩进");
        assert!(!c.undo());
    }

    #[test]
    fn right_click_keeps_the_selection_it_lands_in() {
        let mut c = doc("<title>t</title><p>one two</p><p>three four</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(a, 2));
        assert!(!c.selection_holds(Pos::new(a, 2)));
        c.sel = Selection { anchor: Pos::new(a, 4), head: Pos::new(b, 5) };
        assert!(c.selection_holds(Pos::new(a, 4)));
        assert!(c.selection_holds(Pos::new(a, 6)));
        assert!(c.selection_holds(Pos::new(b, 3)));
        assert!(!c.selection_holds(Pos::new(a, 1)));
        assert!(!c.selection_holds(Pos::new(b, 7)));
        c.clear_block_sel();
        c.select_block(a);
        assert!(c.selection_holds(Pos::new(a, 0)));
        assert!(!c.selection_holds(Pos::new(b, 0)));
    }

    #[test]
    fn relink_image_rewrites_document_and_history() {
        let u = "https://f.cn/a?code=1";
        let mut c = doc(&format!("<title>t</title><p>x</p><img href=\"{u}\"/><table><tr><td><img href=\"{u}\"/></td></tr></table><img href=\"https://e/b.png\"/>"));
        c.checkpoint(EditKind::Other);
        c.doc.blocks.remove(0);
        c.checkpoint(EditKind::Other);
        c.doc.blocks.pop();
        assert!(c.undo());
        assert!(c.relink_image(u, "/lib/assets/a.png"));
        assert!(!xml(&c).contains(u) && xml(&c).matches("/lib/assets/a.png").count() == 2 && xml(&c).contains("https://e/b.png"));
        assert!(c.redo());
        assert!(!xml(&c).contains(u));
        assert!(c.undo() && c.undo());
        assert!(!xml(&c).contains(u) && xml(&c).contains("<p>x</p>"));
        assert!(!c.relink_image(u, "/lib/assets/a.png"));
    }

    #[test]
    fn file_title_keeps_current_and_history_grapheme_boundaries() {
        for title in ["中文", "👩‍💻笔记", "e\u{301}cole"] {
            let mut c = doc("<title>abc</title><p>body</p>");
            c.sel = Selection::caret(Pos::new(TITLE, 1));
            c.checkpoint(EditKind::Other);
            c.receive_file_title(title);
            assert_eq!(c.sel.head.offset, 0);
            assert_eq!(c.undo.back().unwrap().sel().head.offset, 0);
            c.backspace();
            assert_eq!(c.doc.title.text, title);
            assert!(c.undo());
            assert_eq!(c.doc.title.text, title);
        }
    }

    #[test]
    fn unchanged_code_fold_keeps_pending_edit_generation_valid() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"plaintext\"><code>x</code></pre>");
        let code = id(&c, 2);
        let generation = c.generation;
        for block in [code, TITLE, id(&c, 1)] {
            assert!(!c.set_code_folded(block, false));
            assert_eq!(c.generation, generation);
        }
        assert!(c.set_code_folded(code, true));
        let folded_generation = c.generation;
        assert!(folded_generation > generation);
        assert!(!c.set_code_folded(code, true));
        assert_eq!(c.generation, folded_generation);
    }

    #[test]
    fn code_folds_are_saved_not_undone() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"plaintext\"><code>x</code></pre>");
        let code = id(&c, 2);
        c.sel = Selection::caret(Pos::new(code, 1));
        c.checkpoint(EditKind::Other);
        c.insert_text("y");
        assert!(c.set_code_folded(code, true));
        assert!(!c.set_code_folded(code, true));
        assert_eq!(c.block_sel_ids(), vec![code], "the caret leaves the hidden code");
        assert!(xml(&c).contains("<pre lang=\"plaintext\" folded=\"true\"><code>xy</code></pre>"), "{}", xml(&c));
        assert!(c.undo());
        assert!(xml(&c).contains("<pre lang=\"plaintext\" folded=\"true\"><code>x</code></pre>"), "{}", xml(&c));
        assert!(!c.set_code_folded(id(&c, 1), true), "only code blocks");
        c.turn_into(&[code], BlockKind::Text);
        assert!(!c.block(code).unwrap().folded, "{}", xml(&c));
        let c = doc("<title>T</title><pre lang=\"plaintext\" folded=\"true\"><code>x</code></pre>");
        assert_eq!(c.sel.head.block, TITLE, "opening never starts inside folded code");
    }

    #[test]
    fn outline_moves_whole_sections() {
        let src = "<title>T</title><h1>A</h1><p>a</p><h1>B</h1><p>b</p><h2>B1</h2><p>b1</p><h1>C</h1>";
        let mut c = doc(src);
        let (a, b, cc) = (id(&c, 1), id(&c, 3), id(&c, 7));
        assert_eq!(c.section_ids(b).len(), 4);
        let flat = |c: &Core| xml(c).lines().map(str::trim).collect::<String>();
        assert!(c.move_section(b, a, SectionPlace::Before));
        assert!(flat(&c).contains("<h1>B</h1><p>b</p><h2>B1</h2><p>b1</p><h1>A</h1><p>a</p><h1>C</h1>"), "{}", flat(&c));
        c.undo();
        assert_eq!(xml(&c), xml(&doc(src)));
        assert!(c.move_section(b, cc, SectionPlace::Inside));
        assert!(flat(&c).ends_with("<h1>C</h1><h2>B</h2><p>b</p><h3>B1</h3><p>b1</p>"), "{}", flat(&c));
        let mut c = doc(src);
        let (b, b1) = (id(&c, 3), id(&c, 5));
        assert!(c.move_section(b1, b, SectionPlace::After));
        assert!(flat(&c).contains("<h1>B</h1><p>b</p><h1>B1</h1><p>b1</p><h1>C</h1>"), "{}", flat(&c));
        let mut c = doc(src);
        let (a, b, b1) = (id(&c, 1), id(&c, 3), id(&c, 5));
        assert!(!c.move_section(b, b1, SectionPlace::Inside));
        assert!(!c.move_section(a, a, SectionPlace::After));
    }

    #[test]
    fn blocks_dropped_beside_one_make_columns() {
        let src = "<title>T</title><p>a</p><p>b</p><p>c</p>";
        let mut c = doc(src);
        let (a, b, cc) = (id(&c, 1), id(&c, 2), id(&c, 3));
        assert!(c.move_beside(&[b], a, false));
        let flat = |c: &Core| xml(c).lines().map(str::trim).collect::<String>();
        let x = flat(&c);
        assert!(x.contains("<grid><column width-ratio=\"0.5\"><p>a</p></column><column width-ratio=\"0.5\"><p>b</p></column></grid><p>c</p>"), "{x}");
        assert!(c.move_beside(&[cc], b, false));
        assert_eq!(c.column_ratios(c.doc.blocks[0].id).len(), 3, "{}", xml(&c));
        assert!(!c.move_beside(&[a], a, true), "not beside itself");
        let grid = c.doc.blocks[0].id;
        assert!(!c.can_move_beside(&[grid], b), "rows don't go in rows");
        c.undo();
        c.undo();
        assert_eq!(xml(&c), xml(&doc(src)));
        let mut c = doc("<title>T</title><h1>h</h1><p>x</p><p>y</p>");
        let (h, x, y) = (id(&c, 1), id(&c, 2), id(&c, 3));
        assert!(c.move_beside(&[x, y], h, true));
        assert!(flat(&c).contains("<grid><column width-ratio=\"0.5\"><p>x</p><p>y</p></column><column width-ratio=\"0.5\"><h1>h</h1></column></grid>"), "{}", xml(&c));
        assert!(c.move_beside(&[h], x, false));
        assert!(c.doc.blocks.iter().any(|b| matches!(b.kind, BlockKind::Grid)), "{}", xml(&c));
    }

    #[test]
    fn block_menu_acts_on_the_selection() {
        let mut c = doc("<title>T</title><ol><li>a</li></ol><ol><li>b</li></ol><ol><li>c</li></ol><p>d</p>");
        let (a, b, cc, d) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4));
        c.select_blocks(a, cc);
        assert_eq!(c.menu_targets(b), vec![a, b, cc]);
        assert_eq!(c.block_sel_ids(), vec![a, b, cc]);
        c.apply_marks_to_blocks(&[a, b, cc], |m| m.text_color = Some(ColorName("red".into())));
        c.set_block_bg(&[a, b, cc], Some(ColorName("yellow".into())));
        let x = xml(&c);
        assert_eq!(x.matches("red").count(), 3, "{x}");
        assert_eq!(c.menu_targets(d), vec![d]);
        assert_eq!(c.block_sel_ids(), vec![d]);
    }

    #[test]
    fn paste_replaces_a_block_selection() {
        let src = "<title>T</title><p>one</p><h1>two</h1><p>three</p>";
        let mut c = doc(src);
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.select_all();
        c.select_all();
        assert!(c.in_block_mode());
        c.begin_group();
        c.paste_over_block_sel();
        c.paste_markdown("new\nlines");
        c.end_group();
        let x = xml(&c);
        assert!(x.contains("new") && x.contains("lines") && !x.contains("one") && !x.contains("two") && !x.contains("three"), "{x}");
        c.undo();
        assert_eq!(xml(&c), xml(&doc(src)));
        let mut c = doc(src);
        c.select_block(id(&c, 2));
        c.begin_group();
        c.paste_over_block_sel();
        c.paste_text("x");
        c.end_group();
        let x = xml(&c);
        assert!(x.contains("<p>one</p>") && x.contains("<p>x</p>") && !x.contains("two"), "{x}");
        let mut c = doc(src);
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.select_all();
        c.paste_text("y");
        assert!(xml(&c).contains("<p>y</p>") && !xml(&c).contains("one"), "{}", xml(&c));
    }

    #[test]
    fn select_all_twice_deletes_a_folded_tail() {
        let mut c = doc("<title>T</title><h1>a</h1><h2 folded=\"true\">b</h2><p>hidden</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.select_all();
        c.select_all();
        assert_eq!(c.block_sel_ids().len(), 3);
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("hidden"), "{}", xml(&c));
    }

    #[test]
    fn enter_on_a_folded_heading_never_hides_the_new_line() {
        let mut c = doc("<title>T</title><h1>a</h1><p>x</p><h1 folded=\"true\">b</h1><p>hidden</p>");
        let b = id(&c, 3);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.enter();
        assert!(c.units().iter().any(|u| u.id == c.sel.head.block));
        assert!(c.block(b).unwrap().folded);
        assert!(xml(&c).ends_with("<p>hidden</p>\n<h1></h1>\n"), "{}", xml(&c));
    }

    #[test]
    fn code_keeps_equations_as_source_and_never_holds_children() {
        let mut c = doc("<title>T</title><p>e <latex>x^2</latex><ul><li>kid</li></ul></p><p>b <b>bold</b></p>");
        let p = id(&c, 1);
        c.turn_into(&[p], BlockKind::Code { lang: "plaintext".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true });
        assert!(xml(&c).starts_with("<title>T</title>\n<pre lang=\"plaintext\"><code>e x^2</code></pre>\n<ul>"), "{}", xml(&c));
        let mut c = doc("<title>T</title><pre lang=\"plaintext\"><code>c</code></pre><p>b <b>bold</b><ul><li>kid</li></ul></p>");
        c.sel = Selection { anchor: Pos::new(id(&c, 1), 1), head: Pos::new(id(&c, 2), 2) };
        c.delete_selection();
        assert!(xml(&c).starts_with("<title>T</title>\n<pre lang=\"plaintext\"><code>cbold</code></pre>\n<ul>"), "{}", xml(&c));
        let mut c = doc("<title>T</title><hr/><p>a</p>");
        let (hr, a) = (id(&c, 1), id(&c, 2));
        assert!(!c.move_blocks(&[a], hr, DropPlace::FirstChild));
        let mut c = doc("<title>T</title><pre lang=\"rust\"><code>c</code></pre><hr/>");
        let (code, hr) = (id(&c, 1), id(&c, 2));
        c.insert_blocks_at(vec![Block::text("x")], code, DropPlace::FirstChild);
        c.insert_blocks_at(vec![Block::text("y")], hr, DropPlace::FirstChild);
        assert_eq!(xml(&c), "<title>T</title>\n<pre lang=\"rust\"><code>c</code></pre>\n<p>x</p>\n<hr/>\n<p>y</p>\n");
    }

    #[test]
    fn marks_on_selected_blocks_skip_code() {
        let mut c = doc("<title>T</title><p>a</p><pre lang=\"rust\"><code>fn</code></pre>");
        let (p, code) = (id(&c, 1), id(&c, 2));
        c.select_blocks(p, code);
        let ids = c.block_sel_ids();
        assert_eq!(ids, [p, code]);
        c.apply_marks_to_blocks(&ids, |m| m.bold = true);
        c.apply_marks_to_blocks(&ids, |m| m.text_color = Some(ColorName("red".into())));
        assert_eq!(xml(&c), "<title>T</title>\n<p><span text-color=\"red\"><b>a</b></span></p>\n<pre lang=\"rust\"><code>fn</code></pre>\n");
        assert!(c.block(code).unwrap().text.runs.iter().all(|r| r.marks == Marks::default()));
    }

    #[test]
    fn paste_after_a_folded_heading_puts_the_caret_in_it() {
        for md in ["> 引\n>\n> 二段", "| a |\n| - |\n| b |"] {
            let mut c = doc("<title>T</title><h1 folded=\"true\"></h1><p>藏</p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            c.paste_markdown(md);
            c.reveal_caret();
            let h = c.sel.head.block;
            assert!(c.units().iter().any(|u| u.id == h && u.text), "{md:?}: caret on {:?} in\n{}", c.block(h).map(|b| &b.kind), xml(&c));
            assert_eq!(c.text_of(h).unwrap().text, if md.starts_with('>') { "二段" } else { "b" });
        }
    }

    #[test]
    fn a_selection_end_on_a_picture_a_fold_hides_stays_on_it() {
        let mut c = doc("<title>T</title><table><tr><td><p>c</p></td></tr></table><p>a</p><img src=\"x.png\"/><h1 folded=\"true\">H</h1><p>藏</p>");
        let [a, img, h] = [1, 2, 3].map(|i| c.doc.blocks[i].id);
        c.sel = Selection { anchor: Pos::new(a, 0), head: Pos::new(img, 0) };
        c.move_block(h, a, false);
        assert_eq!(c.sel, Selection { anchor: Pos::new(a, 0), head: Pos::new(img, 0) });
        c.reveal_caret();
        assert!(c.units().iter().any(|u| u.id == img), "{}", xml(&c));
    }

    #[test]
    fn asset_refs_keep_a_picture_undo_can_bring_back() {
        let mut c = doc("<title>T</title><img src=\"/lib/.assets/a.png\"/><p>x</p>");
        assert_eq!(c.asset_refs(), ["/lib/.assets/a.png".to_string()]);
        c.delete_block(id(&c, 1));
        assert!(!c.asset_refs().is_empty(), "the picture is one Undo away");
        assert!(c.asset_refs().iter().any(|s| s.ends_with("a.png")));
        assert!(c.undo());
        assert_eq!(c.asset_refs(), ["/lib/.assets/a.png".to_string()]);
        let c = doc("<title cover=\".assets/c.png\">T</title><p>x</p>");
        assert_eq!(c.asset_refs(), [".assets/c.png".to_string()]);
    }

    #[test]
    fn undo_keeps_folds_and_icon() {
        let mut c = doc("<title>T</title><h1>h</h1><p>a</p>");
        let h = id(&c, 1);
        c.sel = Selection::caret(Pos::new(id(&c, 2), 1));
        c.insert_text("b");
        c.toggle_fold(h);
        c.doc.icon = Some("🐱".into());
        c.undo();
        assert_eq!(c.text_of(id(&c, 1)).map(|t| t.text.as_str()), Some("h"));
        assert!(c.block(h).unwrap().folded);
        assert_eq!(c.doc.icon.as_deref(), Some("🐱"));
        assert!(xml(&c).contains("<p>a</p>"), "{}", xml(&c));
    }

    #[test]
    fn image_side_drop_creates_and_extends_grid() {
        for before in [false, true] {
            let mut c = doc("<img src=\"a.png\" caption=\"A\"/><p>Middle</p><img src=\"b.png\" caption=\"B\"/><img src=\"c.png\"/>");
            let (a, b, third) = (c.doc.blocks[0].id, c.doc.blocks[2].id, c.doc.blocks[3].id);
            let original = xml(&c);
            assert!(!c.move_image_beside(a, a, before));
            assert!(c.move_image_beside(b, a, before));
            let g = &c.doc.blocks[0];
            assert_eq!(g.children[usize::from(!before)].children[0].id, b);
            let pair = xml(&c);
            c.undo();
            assert_eq!(xml(&c), original);
            c.redo();
            assert_eq!(xml(&c), pair);
            assert!(c.move_image_beside(third, a, before));
            assert_eq!(c.doc.blocks[0].children.len(), 3);
            assert!(c.move_image_beside(b, third, before));
            assert_eq!(c.doc.blocks[0].children.len(), 3);
            let saved = xml(&c);
            assert_eq!(crate::docxml::serialize(&crate::docxml::parse(&saved).unwrap()), saved);
            assert_eq!(c.block(a).unwrap().id, a);
            assert_eq!(c.block(b).unwrap().id, b);
        }
    }

    #[test]
    fn dropped_images_beside_make_a_row() {
        for before in [false, true] {
            let mut c = doc("<img src=\"a.png\"/><p>after</p>");
            let a = c.doc.blocks[0].id;
            let original = xml(&c);
            let pics = crate::docxml::parse("<title></title><img src=\"x.png\"/><img src=\"y.png\"/>").unwrap().blocks;
            let (x, y) = (pics[0].id, pics[1].id);
            assert!(!c.insert_images_beside(vec![Block::text("no")], a, before));
            assert!(c.insert_images_beside(pics, a, before));
            let row: Vec<BlockId> = c.doc.blocks[0].children.iter().map(|col| col.children[0].id).collect();
            assert_eq!(row, if before { vec![x, y, a] } else { vec![a, x, y] });
            assert_eq!(c.sel.head.block, y);
            let saved = xml(&c);
            assert_eq!(crate::docxml::serialize(&crate::docxml::parse(&saved).unwrap()), saved);
            c.undo();
            assert_eq!(xml(&c), original);
        }
        let mut c = doc("<p>text</p>");
        let p = c.doc.blocks[0].id;
        let pics = crate::docxml::parse("<title></title><img src=\"x.png\"/>").unwrap().blocks;
        assert!(!c.insert_images_beside(pics, p, false));
    }

    #[test]
    fn move_blocks_reorders_nests_and_undoes() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p><ul><li>c</li></ul>");
        let (a, b, li) = (id(&c, 1), id(&c, 2), id(&c, 3));
        assert!(c.move_blocks(&[a], b, DropPlace::After));
        assert!(xml(&c).starts_with("<title>T</title>\n<p>b</p>\n<p>a</p>"), "{}", xml(&c));
        assert!(c.move_blocks(&[a, b], li, DropPlace::FirstChild));
        let li_el = c.block(li).unwrap();
        assert_eq!(li_el.children.iter().map(|x| x.id).collect::<Vec<_>>(), vec![a, b]);
        assert!(!c.move_blocks(&[li], a, DropPlace::After));
        assert!(!c.move_blocks(&[b], a, DropPlace::After));
        c.undo();
        c.undo();
        assert!(xml(&c).starts_with("<title>T</title>\n<p>a</p>\n<p>b</p>"), "{}", xml(&c));
    }

    #[test]
    fn can_fold_follows_feishu() {
        let c = doc(concat!(
            "<title>T</title><h2>h</h2><p>plain</p><p>parent<p>child</p></p><ul><li>leaf</li><li folded=\"true\">gone</li></ul>",
            "<callout emoji=\"💡\"><ul><li>x<ul><li>y</li></ul></li></ul></callout>",
            "<table><tbody><tr><td><h2>in cell</h2></td></tr></tbody></table>"
        ));
        fn walk(list: &[Block], t: &str) -> Option<BlockId> {
            list.iter().find_map(|b| {
                let rows = match &b.kind {
                    BlockKind::Table(tb) => tb.rows.iter().flat_map(|r| r.iter()).find_map(|cell| walk(&cell.blocks, t)),
                    _ => None,
                };
                (b.text.text == t).then_some(b.id).or(rows).or_else(|| walk(&b.children, t))
            })
        }
        let find = |t: &str| walk(&c.doc.blocks, t).unwrap();
        assert!(c.can_fold(find("h")));
        assert!(!c.can_fold(find("plain")));
        assert!(c.can_fold(find("parent")));
        assert!(!c.can_fold(find("leaf")));
        assert!(c.can_fold(find("gone")));
        assert!(!c.can_fold(find("x")));
        assert!(!c.can_fold(find("in cell")));
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut c = doc("<title>T</title><p>a</p>");
        for _ in 0..UNDO_STEPS + 10 {
            c.checkpoint(EditKind::Other);
        }
        assert_eq!(c.undo.len(), UNDO_STEPS);
        for _ in 0..UNDO_MIN_STEPS + 5 {
            c.push_undo(HistoryEntry::Full(std::sync::Arc::new(Snapshot { doc: Document::default(), sel: c.sel, extra_sels: vec![], bytes: UNDO_BYTES / 4 })));
        }
        assert_eq!(c.undo.len(), UNDO_MIN_STEPS);
        assert!(c.undo());
    }

    #[test]
    fn unfolding_to_a_heading_is_saved() {
        let mut c = doc("<title>T</title><h1 folded=\"true\">A</h1><h2>B</h2><p>b1</p>");
        let b = c.doc.blocks[1].id;
        c.dirty = false;
        c.unfold_to(b);
        assert!(c.dirty);
        assert_eq!(xml(&c), "<title>T</title>\n<h1>A</h1>\n<h2>B</h2>\n<p>b1</p>\n");
        c.dirty = false;
        c.unfold_to(b);
        assert!(!c.dirty);
    }

    #[test]
    fn folding_moves_hidden_caret_and_enter_skips_section() {
        let mut c = doc("<title>T</title><h1>A</h1><p>a1</p><h2>B</h2><p>b1</p><h1>C</h1>");
        let (a, b1) = (id(&c, 1), id(&c, 4));
        c.sel = Selection::caret(Pos::new(b1, 1));
        c.toggle_fold(a);
        assert!(c.dirty);
        assert_eq!(c.sel.head, Pos::new(a, 1));
        assert_eq!(c.units().len(), 3);
        c.enter();
        assert_eq!(xml(&c), "<title>T</title>\n<h1 folded=\"true\">A</h1>\n<p>a1</p>\n<h2>B</h2>\n<p>b1</p>\n<h1></h1>\n<h1>C</h1>\n");
    }

    #[test]
    fn undo_into_a_folded_block_puts_the_caret_on_the_fold() {
        let mut c = doc("<title>T</title><p>top</p><table><tbody><tr><td><p>A<p>B</p></p><p>C</p></td></tr></tbody></table>");
        let (a, b, cc) = (id(&c, 2), id(&c, 3), id(&c, 4));
        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(cc, 1) };
        c.insert_text("x");
        c.toggle_fold(a);
        assert!(c.undo());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)), "the caret on the folded block, not in what it hides");
        let us = c.units();
        assert!(us.iter().any(|u| u.id == a && u.scope.is_some()), "still in the cell");
        assert!(c.redo());
        assert_eq!(c.sel, Selection::caret(Pos::new(a, 1)));
        let mut c = doc("<title>T</title><p>top</p><table><tbody><tr><td><p>A<p>B</p></p><p>C</p></td></tr></tbody></table>");
        let (b, cc) = (id(&c, 3), id(&c, 4));
        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(cc, 1) };
        c.insert_text("x");
        assert!(c.undo());
        assert_eq!(c.sel, Selection { anchor: Pos::new(b, 0), head: Pos::new(cc, 1) });
    }

    #[test]
    fn backspace_at_body_start_stays_in_body() {
        for body in ["abc", ""] {
            let mut c = doc(&format!("<title>T</title><p>{body}</p>"));
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            let steps = c.undo.len();
            c.backspace();
            c.delete_to_start();
            assert_eq!(xml(&c), format!("<title>T</title>\n<p>{body}</p>\n"));
            assert_eq!(c.sel.head, Pos::new(b, 0));
            assert_eq!(c.undo.len(), steps);
        }
        let mut c = doc("<title>T</title><p></p><h2>x</h2>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<h2>x</h2>\n");
        assert_eq!(c.sel.head, Pos::new(id(&c, 1), 0));
        for src in ["<ul><li>a</li></ul>", "<h1>a</h1>", "<blockquote><p>a</p></blockquote>", "<checkbox done=\"false\">a</checkbox>"] {
            let mut c = doc(&format!("<title>T</title>{src}"));
            let first = c.units()[1].id;
            c.sel = Selection::caret(Pos::new(first, 0));
            c.backspace();
            assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n", "{src}");
            c.backspace();
            assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n", "{src}");
            assert_ne!(c.sel.head.block, TITLE);
        }
        let mut c = doc("<title>T</title><p>a</p>");
        c.backspace_to_title = true;
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.backspace();
        assert_eq!(c.doc.title.text, "Ta");
        assert_eq!(c.sel.head, Pos::new(TITLE, 1));
        let mut c = doc("<title>T</title><p>a</p><p>b</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        c.delete_forward();
        assert_eq!(xml(&c), "<title>Ta</title>\n<p>b</p>\n");
    }

    #[test]
    fn enter_splits_and_backspace_merges() {
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 5));
        c.enter();
        assert_eq!(c.units().len(), 3);
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, " world");
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>hello world</p>\n");
        assert_eq!(c.sel.head, Pos::new(b, 5));
    }

    #[test]
    fn code_enter_keeps_indent_and_down_leaves_last_block() {
        let mut c = doc("<title>T</title><pre lang=\"py\"><code>def f():\n    x</code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, c.len_of(b)));
        c.enter();
        c.insert_text("y");
        assert!(xml(&c).contains("<pre lang=\"python\"><code>def f():\n    x\n    y</code></pre>"), "{}", xml(&c));
        let t = c.trailing_line();
        assert_ne!(t, b);
        assert_eq!(c.trailing_line(), t);
        assert!(xml(&c).ends_with("</pre>\n<p></p>\n"), "{}", xml(&c));
    }

    #[test]
    fn copy_text_has_no_markdown_marks() {
        let mut c = doc("<title>T</title><h2>Head</h2><p>a <b>b</b></p><ul><li>one</li></ul>");
        let us = c.units();
        assert!(c.copied().is_none());
        let marks = |t: &str| ["#", "- ", "**", "*", "`"].iter().any(|m| t.contains(m));
        c.sel = Selection { anchor: Pos::new(us[2].id, 0), head: Pos::new(us[2].id, 3) };
        assert_eq!(c.copied().unwrap().0, "a b");
        c.sel = Selection { anchor: Pos::new(us[1].id, 0), head: Pos::new(us[3].id, 3) };
        let t = c.copied().unwrap().0;
        assert!(!marks(&t) && t.contains("Head") && t.contains("a b") && t.contains("one"), "{t:?}");
        c.sel = Selection { anchor: Pos::new(TITLE, 0), head: Pos::new(us[2].id, 1) };
        assert_eq!(c.copied().unwrap().0, "T\nHead\na");
        c.select_block(us[1].id);
        c.block_sel_move(true, true);
        c.block_sel_move(true, true);
        let (t, blocks) = c.copied().unwrap();
        assert!(!marks(&t) && t.contains("Head") && t.contains("a b") && t.contains("one"), "{t:?}");
        assert_eq!(blocks.len(), 3);
    }

    #[test]
    fn caret_on_picture_copies_and_cuts_it() {
        let mut c = doc("<title>T</title><p>a</p><img href=\"x.png\"/><p>b</p>");
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[2].id, 0));
        let (_, blocks) = c.copied().expect("a clicked picture is selected");
        assert!(matches!(blocks[..], [Block { kind: BlockKind::Image { .. }, .. }]));
        assert!(c.caret_on_atomic());
        c.backspace();
        assert_eq!(c.doc.blocks.len(), 2);
        c.sel = Selection::caret(Pos::new(us[1].id, 1));
        assert!(!c.caret_on_atomic() && c.copied().is_none());
    }

    #[test]
    fn backspace_stays_inside_table_cells() {
        let src = "<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p><p>y</p></td></tr></table>";
        let mut c = doc(src);
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[2].id, 0));
        c.backspace();
        c.backspace();
        assert_eq!(xml(&c), xml(&doc(src)));
        assert!(!c.in_block_mode());
        c.sel = Selection::caret(Pos::new(us[3].id, 0));
        c.backspace();
        assert_eq!(c.sel.head, Pos::new(us[4].id, 0));
        assert!(xml(&c).contains("<td><p>y</p></td>"), "{}", xml(&c));
        c.backspace();
        assert!(xml(&c).contains("<td><p>x</p></td><td><p>y</p></td>"), "{}", xml(&c));
        assert_eq!(c.sel.head, Pos::new(us[4].id, 0));
        assert!(!c.in_block_mode());
        c.sel = Selection::caret(Pos::new(us[2].id, 1));
        c.delete_forward();
        assert!(xml(&c).contains("<td><p>x</p></td><td><p>y</p></td>"), "{}", xml(&c));
    }

    #[test]
    fn backspace_in_empty_cell_selects_then_deletes_table() {
        let mut c = doc("<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p></td></tr></table><p>cd</p>");
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[3].id, 0));
        c.backspace();
        assert!(c.in_block_mode());
        assert!(xml(&c).contains("<table>"), "{}", xml(&c));
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
        let mut c = doc("<title>T</title><table><tr><td><table><tr><td><p></p></td></tr></table></td><td><p>y</p></td></tr></table>");
        let us = c.units();
        c.sel = Selection::caret(Pos::new(us[1].id, 0));
        c.backspace();
        c.delete_selected_blocks();
        assert_eq!(xml(&c).matches("<table>").count(), 1, "{}", xml(&c));
    }

    #[test]
    fn backspace_after_table_selects_then_deletes_it() {
        let mut c = doc("<title>T</title><p>ab</p><table><tr><td><p>x</p></td><td><p></p></td></tr></table><p></p>");
        let last = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(last, 0));
        c.backspace();
        assert!(c.in_block_mode());
        assert!(xml(&c).contains("<table>"), "{}", xml(&c));
        assert!(!xml(&c).ends_with("<p></p>\n"), "{}", xml(&c));
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "ab");
        assert_eq!(c.sel.head.offset, 2);
        c.backspace();
        assert_eq!(c.text_of(c.sel.head.block).unwrap().text, "a");

        let mut c = doc("<title>T</title><table><tr><td><p>x</p></td></tr></table><p>keep</p>");
        let last = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(last, 0));
        c.backspace();
        assert!(c.in_block_mode());
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>keep</p>\n");
    }

    #[test]
    fn a_table_caption_survives_editing_saving_and_reopening() {
        let mut c = doc("<title>T</title><table><tr><td><p>a</p></td></tr></table><p>b</p>");
        let t = c.doc.blocks[0].id;
        c.checkpoint(EditKind::Typing);
        let Some(b) = c.block_mut(t) else { panic!() };
        let BlockKind::Table(tt) = &mut b.kind else { panic!("table expected") };
        tt.caption = Some("材料 $x^2$".into());
        let saved = xml(&c);
        assert!(saved.contains("<table caption=\"材料 $x^2$\">"), "{saved}");
        let mut c2 = doc(&saved);
        let t2 = c2.doc.blocks[0].id;
        let BlockKind::Table(t2t) = &c2.doc.blocks[0].kind else { panic!() };
        assert_eq!(t2t.caption.as_deref(), Some("材料 $x^2$"));
        assert_eq!(xml(&c2), saved);
        c2.checkpoint(EditKind::Typing);
        let BlockKind::Table(t3) = &mut c2.block_mut(t2).unwrap().kind else { panic!() };
        t3.caption = None;
        assert!(!xml(&c2).contains("caption="), "{}", xml(&c2));
        assert!(c2.undo());
        assert!(xml(&c2).contains("caption=\"材料 $x^2$\""));
        assert!(c.undo());
        assert!(!xml(&c).contains("caption="));
    }

    #[test]
    fn delete_before_table_selects_it() {
        let mut c = doc("<title>T</title><p>ab</p><table><tr><td><p>x</p></td></tr></table>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 2));
        c.delete_forward();
        assert!(c.in_block_mode());
        c.delete_selected_blocks();
        assert!(!xml(&c).contains("<table>"), "{}", xml(&c));
    }

    #[test]
    fn tab_steps_through_table_cells() {
        let mut c = doc("<title>T</title><table><tr><td><p></p></td><td><p></p></td></tr></table><p></p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 0));
        c.insert_text("a");
        assert!(c.cell_step(true));
        c.insert_text("b");
        assert!(c.cell_step(true));
        c.insert_text("c");
        assert!(c.cell_step(false));
        assert!(c.cell_step(false));
        c.insert_text("X");
        let out = xml(&c);
        assert!(out.contains("<td><p>aX</p></td>"), "{out}");
        assert!(out.contains("<td><p>b</p></td>"), "{out}");
        assert!(out.contains("<td><p>c</p></td>"), "{out}");
        assert_eq!(out.matches("<tr>").count(), 2, "{out}");
        let p = c.units().last().unwrap().id;
        c.sel = Selection::caret(Pos::new(p, 0));
        assert!(!c.cell_step(true));
    }

    #[test]
    fn up_down_keep_the_table_column() {
        let row = |r: usize| format!("<tr>{}</tr>", ["A", "B", "C"].map(|k| format!("<td><p>{k}{r}</p></td>")).concat());
        let c = doc(&format!("<title>T</title><p>before</p><table>{}{}{}</table><p>after</p>", row(1), row(2), row(3)));
        let us = c.units();
        let at = |name: &str| us.iter().position(|u| c.text_of(u.id).is_some_and(|t| t.text == name)).unwrap();
        let name = |k: Option<usize>| k.map(|k| c.text_of(us[k].id).unwrap().text.clone());
        assert_eq!(name(c.cell_vertical(&us, at("B2"), false).unwrap()).as_deref(), Some("B1"));
        assert_eq!(name(c.cell_vertical(&us, at("B2"), true).unwrap()).as_deref(), Some("B3"));
        assert_eq!(name(c.cell_vertical(&us, at("C1"), false).unwrap()).as_deref(), Some("before"));
        assert_eq!(name(c.cell_vertical(&us, at("A3"), true).unwrap()).as_deref(), Some("after"));
        assert_eq!(c.cell_vertical(&us, at("before"), true), None);
        let c = doc("<title>T</title><table><tr><td><p>a</p></td><td><p>b</p></td></tr></table>");
        let us = c.units();
        assert_eq!(c.cell_vertical(&us, 1, true), Some(None));
        let c = doc("<title>T</title><table><tr><td><p>x</p><p>y</p></td></tr><tr><td><p>z</p></td></tr></table>");
        let us = c.units();
        assert_eq!(c.cell_vertical(&us, 1, true), None);
        assert_eq!(c.cell_vertical(&us, 2, true), Some(Some(3)));
        assert_eq!(c.cell_vertical(&us, 3, false), Some(Some(2)));
    }

    #[test]
    fn typed_url_becomes_link() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.insert_text("见 www.a.com/x).");
        c.insert_text(" ");
        assert!(c.autolink());
        c.insert_text("https:// ");
        assert!(!c.autolink());
        assert!(xml(&c).contains("<p>见 <a href=\"https://www.a.com/x\">www.a.com/x</a>). https:// </p>"), "{}", xml(&c));
    }

    fn type_like_view(c: &mut Core, s: &str) {
        for ch in s.chars() {
            let t = ch.to_string();
            if c.pair_before(&t) { c.markdown_inline_shortcut(); continue; }
            c.insert_text(&t);
            c.smart_typed(&t);
            c.calc_typed(&t);
            c.pair_typed(&t);
            if t == " " { let _ = c.markdown_block_shortcut() || c.markdown_divider(); } else if t == "-" { c.markdown_divider(); }
            c.markdown_inline_shortcut();
        }
    }

    #[test]
    fn a_sum_typed_gets_its_answer() {
        let text = |c: &Core, n| c.text_of(id(c, n)).unwrap().text.clone();
        let sheet = |on: bool| { let mut c = doc("<title>T</title><p></p><p>了</p><pre><code></code></pre>"); c.typing.calc = on; c.sel = Selection::caret(Pos::new(id(&c, 1), 0)); c };
        let mut c = sheet(false);
        type_like_view(&mut c, "1+2=");
        assert_eq!(text(&c, 1), "1+2=", "off until turned on");
        for pairs in [false, true] {
            let mut c = sheet(true);
            c.typing.auto_pair = pairs;
            type_like_view(&mut c, "3.14*2.5+(144)^0.5=");
            assert_eq!(text(&c, 1), "3.14*2.5+(144)^0.5=19.85");
            assert_eq!(c.sel.head.offset, text(&c, 1).len());
            c.undo();
            assert_eq!(text(&c, 1), "3.14*2.5+(144)^0.5=");
        }
        let mut c = sheet(true);
        type_like_view(&mut c, "2*3*4= 好 *5* 3*a* 4*5=");
        assert_eq!(text(&c, 1), "2*3*4=24 好 5 3a 4*5=20");
        assert!(xml(&c).contains("<p>2*3*4=24 好 <em>5</em> 3<em>a</em> 4*5=20</p>"), "still slanted: {}", xml(&c));
        c.sel = Selection::caret(Pos::new(id(&c, 2), 0));
        type_like_view(&mut c, "1+2=");
        assert_eq!(text(&c, 2), "1+2=了", "before a word: as typed");
        let code = c.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::Code { .. })).unwrap().id;
        c.sel = Selection::caret(Pos::new(code, 0));
        type_like_view(&mut c, "1+2=");
        assert_eq!(c.text_of(code).unwrap().text, "1+2=");
    }

    #[test]
    fn a_sum_is_answered_once_and_only_in_the_text() {
        let sheet = || { let mut c = doc("<title>T</title><p></p><p><b>3*4</b></p><ul><li></li></ul>"); c.typing.calc = true; c.sel = Selection::caret(Pos::new(id(&c, 1), 0)); c };
        let text = |c: &Core, b| c.text_of(b).unwrap().text.clone();
        let mut c = sheet();
        let p = id(&c, 1);
        type_like_view(&mut c, "（1＋2）×3＝");
        assert_eq!(text(&c, p), "（1＋2）×3＝9");
        type_like_view(&mut c, "=");
        assert_eq!(text(&c, p), "（1＋2）×3＝9=", "the answer is no sum");
        assert!(!c.calc_typed("x") && !c.calc_typed(""));
        let mut c = sheet();
        type_like_view(&mut c, "1+2=");
        c.undo();
        type_like_view(&mut c, "=");
        assert_eq!(text(&c, id(&c, 1)), "1+2==");
        let mut c = sheet();
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        type_like_view(&mut c, " 1+2=");
        assert_eq!(c.doc.title.text, "T 1+2=");
        let mut c = sheet();
        let b = id(&c, 2);
        c.sel = Selection::caret(Pos::new(b, 3));
        type_like_view(&mut c, "=");
        assert_eq!(text(&c, b), "3*4=12");
        assert!(xml(&c).contains("<b>3*4=12</b>"), "{}", xml(&c));
        c.sel = Selection { anchor: Pos::new(b, 3), head: Pos::new(b, 6) };
        assert!(!c.calc_typed("="), "a selection is not a caret");
        type_like_view(&mut c, "=");
        assert_eq!(text(&c, b), "3*4=12");
    }

    #[test]
    fn typing_options() {
        let text = |c: &Core, n| c.text_of(id(c, n)).unwrap().text.clone();
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.typing.md_shortcuts = false;
        type_like_view(&mut c, "# a **b** `c`");
        assert_eq!(xml(&c), "<title>T</title>\n<p># a **b** `c`</p>\n");
        assert!(!c.markdown_enter_shortcut());
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        type_like_view(&mut c, "# a **b**");
        assert_eq!(xml(&c), "<title>T</title>\n<h1>a <b>b</b></h1>\n");

        let mut c = doc("<title>T</title><p></p><p></p><pre><code></code></pre>");
        c.typing.smart_punct = true;
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        type_like_view(&mut c, "\"Don't\" she said -- 'yes'...");
        assert_eq!(text(&c, 1), "“Don’t” she said — ‘yes’…");
        c.sel = Selection::caret(Pos::new(id(&c, 2), 0));
        type_like_view(&mut c, "---");
        assert!(xml(&c).contains("<hr/>"), "{}", xml(&c));
        let code = c.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::Code { .. })).unwrap().id;
        c.sel = Selection::caret(Pos::new(code, 0));
        type_like_view(&mut c, "x = \"a\" -- 1...");
        assert_eq!(c.text_of(code).unwrap().text, "x = \"a\" -- 1...");
        let mut c = doc("<title>T</title><p>a</p>");
        c.typing.smart_punct = true;
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        type_like_view(&mut c, " \"");
        assert_eq!(text(&c, 1), "a “");

        let mut c = doc("<title>T</title><p></p><p>word</p><p>it</p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "f(x) 「好」 [");
        assert_eq!(text(&c, 1), "f(x) 「好」 []");
        assert_eq!(c.sel.head.offset, "f(x) 「好」 [".len());
        c.unpair_backspace();
        assert_eq!(text(&c, 1), "f(x) 「好」 ");
        let w = id(&c, 2);
        c.sel = Selection { anchor: Pos::new(w, 0), head: Pos::new(w, 4) };
        type_like_view(&mut c, "(");
        assert_eq!(text(&c, 2), "(word)");
        assert_eq!((c.sel.anchor.offset, c.sel.head.offset), (1, 5));
        c.sel = Selection::caret(Pos::new(w, 0));
        type_like_view(&mut c, "\"");
        assert_eq!(text(&c, 2), "\"(word)", "before a word: no pair");
        let i = id(&c, 3);
        c.sel = Selection::caret(Pos::new(i, 2));
        type_like_view(&mut c, "'s");
        assert_eq!(text(&c, 3), "it's");
        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        type_like_view(&mut c, "a `x` b");
        assert_eq!(xml(&c), "<title>T</title>\n<p>a <code>x</code> b</p>\n");

        for (n, unit) in [(0, "\t"), (2, "  "), (4, "    ")] {
            let t = Typing { code_indent: n, ..Default::default() };
            assert_eq!(t.indent(), unit);
        }
    }

    #[test]
    fn auto_pair_triple_backticks_and_quotes() {
        let text = |c: &Core, b| c.text_of(b).unwrap().text.clone();
        let enter_like_view = |c: &mut Core| {
            if !c.markdown_enter_shortcut() { c.enter(); }
        };
        let bs_like_view = |c: &mut Core| {
            if !c.unpair_backspace() { c.backspace(); }
        };

        for auto_pair in [false, true] {
            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = auto_pair;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, "`");
            assert_eq!(text(&c, b), if auto_pair { "``" } else { "`" });
            assert_eq!(c.sel.head.offset, 1);
            type_like_view(&mut c, "`");
            assert_eq!(text(&c, b), "``");
            assert_eq!(c.sel.head.offset, 2);
            type_like_view(&mut c, "`");
            assert_eq!(text(&c, b), "```", "auto_pair={auto_pair}: 3rd backtick must not pair");
            assert_eq!(c.sel.head.offset, 3);
            type_like_view(&mut c, "`");
            assert_eq!(text(&c, b), "````", "auto_pair={auto_pair}: 4th backtick must not pair");
            assert_eq!(c.sel.head.offset, 4);

            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = auto_pair;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, "``` ");
            assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })), "auto_pair={auto_pair}: {}", xml(&c));
            assert_eq!(text(&c, b), "", "auto_pair={auto_pair}: no stray backtick on space");
            assert_eq!(c.sel.head, Pos::new(b, 0));
            c.undo();
            assert_eq!(text(&c, b), "``` ", "auto_pair={auto_pair}: undo restores clean fence");

            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = auto_pair;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, "```");
            enter_like_view(&mut c);
            assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })), "auto_pair={auto_pair}: {}", xml(&c));
            assert_eq!(text(&c, b), "", "auto_pair={auto_pair}: no stray backtick on enter");
            assert_eq!(c.sel.head, Pos::new(b, 0));

            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = auto_pair;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, "```rust ");
            assert!(matches!(c.kind_of(b), Some(BlockKind::Code { lang, .. }) if lang == "Rust"), "auto_pair={auto_pair}: {}", xml(&c));
            assert_eq!(text(&c, b), "", "auto_pair={auto_pair}: no stray backtick on lang + space");
            assert_eq!(c.take_explicit_code_fence(), Some((b, "Rust".into())));

            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = auto_pair;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, "```python");
            assert_eq!(text(&c, b), "```python", "auto_pair={auto_pair}: no stray backtick while typing lang");
            assert_eq!(c.sel.head.offset, "```python".len());
            enter_like_view(&mut c);
            assert!(matches!(c.kind_of(b), Some(BlockKind::Code { lang, .. }) if lang == "Python"), "auto_pair={auto_pair}: {}", xml(&c));
            assert_eq!(text(&c, b), "", "auto_pair={auto_pair}: no stray backtick on lang + enter");
            assert_eq!(c.take_explicit_code_fence(), Some((b, "Python".into())));
        }

        let mut c = doc("<title>T</title><p> hello</p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "```");
        assert_eq!(text(&c, b), "``` hello");
        assert_eq!(c.sel.head.offset, 3);
        enter_like_view(&mut c);
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })));
        assert_eq!(text(&c, b), " hello");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        c.typing.md_shortcuts = false;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "``` text");
        assert_eq!(text(&c, b), "``` text");
        assert_eq!(c.sel.head.offset, "``` text".len());

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "mid ```text");
        assert_eq!(text(&c, b), "mid ```text");
        type_like_view(&mut c, "```");
        assert_eq!(text(&c, b), "mid ```text```");
        type_like_view(&mut c, " `code`");
        assert_eq!(xml(&c), "<title>T</title>\n<p>mid ```text``` <code>code</code></p>\n");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "`code`");
        assert_eq!(xml(&c), "<title>T</title>\n<p><code>code</code></p>\n");

        for q in ["\"", "'"] {
            let mut c = doc("<title>T</title><p></p>");
            c.typing.auto_pair = true;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            type_like_view(&mut c, q);
            assert_eq!(text(&c, b), format!("{q}{q}"));
            assert_eq!(c.sel.head.offset, 1);
            type_like_view(&mut c, q);
            assert_eq!(text(&c, b), format!("{q}{q}"));
            assert_eq!(c.sel.head.offset, 2);
            type_like_view(&mut c, q);
            assert_eq!(text(&c, b), format!("{q}{q}{q}"));
            assert_eq!(c.sel.head.offset, 3);
            type_like_view(&mut c, &format!("doc{q}{q}{q}"));
            assert_eq!(text(&c, b), format!("{q}{q}{q}doc{q}{q}{q}"));
            type_like_view(&mut c, &format!(" {q}ok{q}"));
            assert_eq!(text(&c, b), format!("{q}{q}{q}doc{q}{q}{q} {q}ok{q}"));
        }

        let mut c = doc("<title>T</title><pre lang=\"python\"><code></code></pre>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "\"\"\"doc\"\"\"\n'''alt'''\n```md\n\"ok\" 'x' `y` () [] {}");
        assert_eq!(text(&c, b), "\"\"\"doc\"\"\"\n'''alt'''\n```md\n\"ok\" 'x' `y` () [] {}");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "`");
        bs_like_view(&mut c);
        assert_eq!(text(&c, b), "", "backspace on empty backtick pair removes both");
        type_like_view(&mut c, "```");
        bs_like_view(&mut c);
        assert_eq!(text(&c, b), "``", "backspace after 3rd backtick removes only 3rd");
        type_like_view(&mut c, "` ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })));
        assert_eq!(text(&c, b), "");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "``");
        bs_like_view(&mut c);
        assert_eq!(text(&c, b), "`");
        type_like_view(&mut c, "`` ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })));
        assert_eq!(text(&c, b), "");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        c.typing.smart_punct = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "``` ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { .. })));
        assert_eq!(text(&c, b), "");

        let mut c = doc("<title>T</title><p></p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "x``` ``y``");
        assert_eq!(text(&c, b), "x``` ``y``");

        let mut c = doc("<title>T</title><p>word</p>");
        c.typing.auto_pair = true;
        let b = id(&c, 1);
        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(b, 4) };
        type_like_view(&mut c, "`");
        assert_eq!(text(&c, b), "`word`");
        assert_eq!((c.sel.anchor.offset, c.sel.head.offset), (1, 5));

        let mut c = doc("<title>T</title><blockquote><p></p></blockquote>");
        c.typing.auto_pair = true;
        let b = c.doc.blocks[0].children[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, "```js ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { lang, .. }) if lang == "JavaScript"));
        assert_eq!(text(&c, b), "");
    }

    #[test]
    fn cjk_spacing_typed_and_whole_document() {
        let mut c = doc("<title>T</title><p>用</p><pre lang=\"go\"><code>中a</code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "用".len()));
        for s in ["i", "Phone", "拍了3张", " ", "a"] {
            c.insert_text(s);
            c.space_typed(s.len());
        }
        assert_eq!(c.text_of(b).unwrap().text, "用 iPhone 拍了 3 张 a");
        assert_eq!(c.sel.head.offset, c.text_of(b).unwrap().len());
        let code = id(&c, 2);
        c.sel = Selection::caret(Pos::new(code, "中a".len()));
        c.insert_text("文");
        assert!(!c.space_typed("文".len()));
        assert_eq!(c.text_of(code).unwrap().text, "中a文");

        let mut c = doc("<title>标题v2</title><h2 folded=\"true\">折叠a</h2><p>藏b</p><table><tr><td><p>格c</p></td></tr></table><ul><li>一<ul><li>二d</li></ul></li></ul><pre><code>码e</code></pre>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "折叠a".len()));
        let before = xml(&c);
        assert_eq!(c.space_document(), 5);
        let after = xml(&c);
        for t in ["标题 v2", "折叠 a", "藏 b", "格 c", "二 d", "码e"] { assert!(after.contains(t), "{t}: {after}"); }
        assert_eq!(c.sel.head.offset, "折叠 a".len());
        assert_eq!(c.space_document(), 0);
        c.undo();
        assert_eq!(xml(&c), before);
    }

    #[test]
    fn list_enter_on_empty_exits() {
        let mut c = doc("<title>T</title><ul><li>a</li></ul>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.enter();
        c.enter();
        assert!(xml(&c).contains("<ul>\n  <li>a</li>\n</ul>\n<p></p>"), "{}", xml(&c));
    }

    #[test]
    fn markdown_shortcuts() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        for ch in ["#", "#", " "] {
            c.insert_text(ch);
        }
        assert!(c.markdown_block_shortcut());
        assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: 2, .. })));
        c.insert_text("a**b*");
        assert!(!c.markdown_inline_shortcut());
        c.insert_text("*");
        assert!(c.markdown_inline_shortcut());
        assert_eq!(xml(&c), "<title>T</title>\n<h2>a<b>b</b></h2>\n");
        c.undo();
        assert_eq!(c.text_of(b).unwrap().text, "a**b**");
    }

    #[test]
    fn a_divider_in_a_cell_has_a_line_after_it() {
        let mut c = doc("<title>T</title><table><colgroup><col width=\"100\"/><col width=\"100\"/></colgroup><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table>");
        let a = c.units().iter().find(|u| c.is_in_table(u.id)).unwrap().id;
        c.sel = Selection::caret(Pos::new(a, 1));
        let d = c.insert_block(Block::new(BlockKind::Divider, RichText::default()));
        let p = c.ensure_paragraph_after(d);
        assert_eq!(c.cell_of(p), c.cell_of(a));
        assert!(xml(&c).contains("<td><p>a</p><hr/><p></p></td><td><p>b</p></td>"), "{}", xml(&c));
    }

    #[test]
    fn selected_cells_turn_into_equations() {
        let src = "<title>T</title><table><colgroup><col width=\"100\"/><col width=\"100\"/><col width=\"100\"/></colgroup><tbody><tr><td><p>a+b</p></td><td><p>x^2</p><p></p></td><td><p>keep</p></td></tr></tbody></table>";
        let mut c = doc(src);
        let table = c.doc.blocks[0].id;
        c.select_cells(crate::editor::table_ops::CellSel { table, anchor: (0, 0), head: (0, 1), kind: crate::editor::table_ops::CellSelKind::Range });
        assert_eq!(c.cells_to_equations(), 2);
        let out = xml(&c);
        assert!(out.contains("<td><p><latex>a+b</latex></p></td><td><p><latex>x^2</latex></p><p></p></td><td><p>keep</p></td>"), "{out}");
        c.undo();
        assert!(xml(&c).contains("<td><p>a+b</p></td><td><p>x^2</p><p></p></td>"), "{}", xml(&c));
    }

    #[test]
    fn equations_in_table_cells() {
        let src = "<title>T</title><table><colgroup><col width=\"100\"/><col width=\"100\"/></colgroup><tbody><tr><td><p></p></td><td><p>a+b</p></td></tr></tbody></table>";
        let mut c = doc(src);
        let cells: Vec<BlockId> = c.units().iter().filter(|u| c.is_in_table(u.id)).map(|u| u.id).collect();
        assert_eq!(cells.len(), 2);
        c.sel = Selection::caret(Pos::new(cells[0], 0));
        c.insert_text("$x^2$");
        assert!(c.markdown_inline_shortcut());
        c.sel = Selection { anchor: Pos::new(cells[1], 0), head: Pos::new(cells[1], 3) };
        assert!(c.selection_to_equation().is_some());
        let out = xml(&c);
        assert!(out.contains("<td><p><latex>x^2</latex></p></td><td><p><latex>a+b</latex></p></td>"), "{out}");
        assert_eq!(crate::docxml::serialize(&crate::docxml::parse(&out).unwrap()), out);
        let md = crate::markdown::write_file(&c.doc, "", None);
        assert!(md.contains("| $x^2$ | $a+b$ |"), "{md}");
        let back = crate::markdown::parse_file(&md, "t", None);
        assert_eq!(crate::markdown::write_file(&back, "", None), md);
        let BlockKind::Table(t) = &back.blocks[0].kind else { panic!("{md}") };
        assert_eq!(t.rows[0][1].blocks[0].text.runs[0].marks.inline.as_ref().and_then(Inline::equation), Some("a+b"));
    }

    #[test]
    fn markdown_equations() {
        for (typed_text, src) in [
            ("x $a^2$", Some("a^2")),
            ("x $$b$$", Some("b")),
            ("x$a$", None),
            ("$ $", None),
            ("价格：$5", None),
            ("QPS：$1000 / 30 = 33$", Some("1000 / 30 = 33")),
            ("外推：$1 \\\\times 2 = 2$", Some("1 \\times 2 = 2")),
        ] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, typed_text);
            let t = c.text_of(b).unwrap().text.clone();
            match src {
                Some(src) => {
                    let at = t.rfind(EQUATION).unwrap();
                    assert_eq!(c.equation_source(Pos::new(b, at)).as_deref(), Some(src), "{typed_text}");
                    assert_eq!(c.sel.head.offset, t.len());
                }
                None => assert!(!t.contains(EQUATION), "{typed_text}"),
            }
        }
    }

    #[test]
    fn equation_delimiters_first() {
        for (pair, inside, source) in [("$$", 1, "X_t"), ("$$$$", 2, "\\frac{a}{b}")] {
            for after in ["", " cd"] {
                let mut c = doc("<title>T</title><p></p>");
                let b = id(&c, 1);
                c.sel = Selection::caret(Pos::new(b, 0));
                typed(&mut c, &format!("ab {pair}{after}"));
                c.sel = Selection::caret(Pos::new(b, 3 + inside));
                typed(&mut c, source);
                assert!(!c.equation_on_leave(), "still inside");
                assert!(!c.text_of(b).unwrap().text.contains(EQUATION));
                let raw = c.text_of(b).unwrap().text.clone();
                c.sel = Selection::caret(Pos::new(b, raw.len()));
                assert!(c.equation_on_leave());
                assert_eq!(c.equation_source(Pos::new(b, 3)).as_deref(), Some(source.replace("\\\\", "\\").as_str()));
                assert_eq!(c.text_of(b).unwrap().text, format!("ab {EQUATION}{after}"));
                assert_eq!(c.sel.head.offset, c.text_of(b).unwrap().len(), "the caret stays after the text");
                assert!(!c.equation_on_leave(), "once");
                c.undo();
                assert_eq!(c.text_of(b).unwrap().text, raw);
            }
        }
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "ab $$");
        c.sel = Selection::caret(Pos::new(b, 4));
        typed(&mut c, "y");
        c.sel = Selection::caret(Pos::new(b, 1));
        assert!(c.equation_on_leave());
        assert_eq!(c.sel.head.offset, 1);
        assert_eq!(c.equation_source(Pos::new(b, 3)).as_deref(), Some("y"));
    }

    #[test]
    fn equation_delimiters_first_rules() {
        for (text, inside, typed_in) in [("$$", 1, "5 and 6 "), ("x$$", 2, "a"), ("$ $", 1, "")] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, text);
            c.sel = Selection::caret(Pos::new(b, inside));
            typed(&mut c, typed_in);
            let len = c.text_of(b).unwrap().len();
            c.sel = Selection::caret(Pos::new(b, len));
            assert!(!c.equation_on_leave(), "{text} {typed_in}");
            assert!(!c.text_of(b).unwrap().text.contains(EQUATION), "{text} {typed_in}");
        }
        let mut c = doc("<title>T</title><p>$a$ b</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        assert!(!c.equation_on_leave());
        c.sel = Selection::caret(Pos::new(b, 5));
        assert!(!c.equation_on_leave());
    }

    #[test]
    fn equation_edits_coalesce() {
        let mut c = doc("<title>T</title><p>ab</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        let p = c.insert_equation("").unwrap();
        c.break_coalescing();
        for s in ["x", "x^", "x^2"] {
            c.set_equation_source(p, s);
        }
        assert_eq!(c.equation_source(p).as_deref(), Some("x^2"));
        c.undo();
        assert_eq!(c.equation_source(p).as_deref(), Some(""));
        c.undo();
        assert_eq!(c.text_of(b).unwrap().text, "ab");
    }

    #[test]
    fn tab_indents_under_previous() {
        let mut c = doc("<title>T</title><ul><li>a</li><li>b</li><li>c</li></ul>");
        let b = id(&c, 2);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.indent();
        assert_eq!(c.doc.blocks.len(), 2);
        assert_eq!(c.doc.blocks[0].children.len(), 1);
        c.outdent();
        assert_eq!(c.doc.blocks.len(), 3);
    }

    #[test]
    fn cross_block_delete() {
        let mut c = doc("<title>T</title><p>abc</p><hr/><h1>def</h1>");
        let a = id(&c, 1);
        let d = id(&c, 3);
        c.sel = Selection { anchor: Pos::new(a, 1), head: Pos::new(d, 2) };
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>af</p>\n");
    }

    #[test]
    fn ordered_numbering() {
        let c = doc("<title>T</title><ol><li>a</li><li>b</li></ol><p>x</p><ol><li seq=\"5\">c</li><li>d</li></ol>");
        let bl = &c.doc.blocks;
        assert_eq!(ordered_number(bl, 1), 2);
        assert_eq!(ordered_number(bl, 4), 6);
        assert_eq!(ordered_marker(3, 1), "c.");
        assert_eq!(ordered_marker(4, 2), "iv.");
    }

    #[test]
    fn paste_multiline() {
        let mut c = doc("<title>T</title><p>xy</p>");
        let a = id(&c, 1);
        c.sel = Selection::caret(Pos::new(a, 1));
        c.paste_text("1\n2\n3");
        assert_eq!(xml(&c), "<title>T</title>\n<p>x1</p>\n<p>2</p>\n<p>3y</p>\n");
        assert_eq!(c.sel.head.offset, 1);
    }

    #[test]
    fn paste_markdown_targets() {
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.paste_markdown("# H\n- a\n**b**");
        assert_eq!(xml(&c), "<title>T</title>\n<h1>H</h1>\n<ul>\n  <li>a</li>\n</ul>\n<p><b>b</b></p>\n");
        let mut c = doc("<title>T</title><p>xy</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.paste_markdown("# H");
        assert_eq!(xml(&c), "<title>T</title>\n<p>x# Hy</p>\n");
        let mut c = doc("<title>T</title><p>xy</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.paste_markdown("a\n\n\n**b**");
        assert_eq!(xml(&c), "<title>T</title>\n<p>xa</p>\n<p><b>b</b>y</p>\n");
        let mut c = doc("<title>T</title><p>xy</p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        c.paste_markdown("# H\n\n**b**");
        assert_eq!(xml(&c), "<title>T</title>\n<p>x</p>\n<h1>H</h1>\n<p><b>b</b>y</p>\n");
        let mut c = doc("<title>T</title><p>body</p>");
        c.sel = Selection::caret(Pos::new(TITLE, 1));
        c.paste_markdown("A\nB");
        assert_eq!(xml(&c), "<title>TA</title>\n<p>B</p>\n<p>body</p>\n");
        assert_eq!(c.sel.head, Pos::new(id(&c, 1), 1));
    }

    #[test]
    fn paste_markdown_display_math_into_nonempty_block() {
        let mut c = doc("<title>T</title><p>x</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        c.paste_markdown("$$\nV = I R\n$$\nafter");
        assert_eq!(c.doc.blocks[0].text.text, "x");
        assert_eq!(c.doc.blocks[1].text.text, EQUATION);
        let equation = c.doc.blocks.iter().find(|b| b.text.text == EQUATION).unwrap();
        assert_eq!(c.equation_source(Pos::new(equation.id, 0)).as_deref(), Some("V = I R"));
        assert!(c.doc.blocks.iter().any(|b| b.text.text == "after"));
    }

    #[test]
    fn paste_images_at_selection_undo_and_round_trip() {
        for (body, range, before, after) in [
            ("前后", 3..3, "前", "后"),
            ("前删除后", 3..9, "前", "后"),
            ("", 0..0, "", ""),
        ] {
            let mut c = doc(&format!("<title>T</title><p>{body}</p>"));
            let p = id(&c, 1);
            c.sel = Selection { anchor: Pos::new(p, range.start), head: Pos::new(p, range.end) };
            let original = xml(&c);
            let selection = c.sel;
            let images = crate::docxml::parse("<title></title><img src=\"a.png\"/><img src=\"b.png\"/><p></p>").unwrap();
            c.paste_blocks(images.blocks);
            let blocks = &c.doc.blocks;
            let first = usize::from(!before.is_empty());
            assert_eq!(blocks.len(), first + 3);
            if first > 0 { assert_eq!(blocks[0].text.text, before); }
            assert!(matches!(&blocks[first].kind, BlockKind::Image { src, .. } if src == "a.png"));
            assert!(matches!(&blocks[first + 1].kind, BlockKind::Image { src, .. } if src == "b.png"));
            assert_eq!(blocks[first + 2].text.text, after);
            assert_eq!(c.sel, Selection::caret(Pos::new(blocks[first + 2].id, 0)));
            let pasted = xml(&c);
            assert_eq!(xml(&doc(&pasted)), pasted);
            assert!(c.undo());
            assert_eq!(xml(&c), original);
            assert_eq!(c.sel, selection);
            assert!(c.redo());
            assert_eq!(xml(&c), pasted);
        }
    }

    #[test]
    fn paste_blocks_into_code_flattens() {
        let mut c = doc("<title>T</title><pre lang=\"python\"><code></code></pre>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        let src = crate::docxml::parse("<title>x</title><ul><li><b>a</b><ul><li>b</li></ul></li></ul><p>c</p>").unwrap();
        c.paste_blocks(src.blocks);
        assert_eq!(c.text_of(id(&c, 1)).unwrap().text, "a\n  b\nc");
    }

    #[test]
    fn paste_table_into_table() {
        let mut c = doc("<title>T</title><table><tbody><tr><td><p>1</p></td><td><p>2</p></td></tr></tbody></table>");
        let cell = id(&c, 2);
        c.sel = Selection::caret(Pos::new(cell, 0));
        let src = crate::docxml::parse("<title>x</title><table><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p>c</p></td><td><p>d</p></td></tr></tbody></table>").unwrap();
        c.paste_blocks(src.blocks);
        let t = c.doc.blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Table(t) => Some(t.clone()),
            _ => None,
        });
        let t = t.unwrap();
        let cells: Vec<String> = t.cells().map(|(_, _, c)| c.blocks[0].text.text.clone()).collect();
        assert_eq!((t.rows.len(), t.ncols()), (2, 3));
        assert_eq!(cells, ["1", "a", "b", "", "c", "d"]);
        assert!(c.cell_sel.is_some());
        let mut c = doc("<title>T</title><table><tbody><tr><td><p>1</p></td></tr></tbody></table>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 1));
        let src = crate::docxml::parse("<title>x</title><p>p</p><table><tbody><tr><td><p>a</p></td></tr></tbody></table>").unwrap();
        c.paste_blocks(src.blocks);
        assert_eq!(c.notice, Some("当前位置不支持粘贴表格"));
        assert_eq!(c.text_of(id(&c, 1)).unwrap().text, "1p");
    }

    fn typed(c: &mut Core, s: &str) {
        for ch in s.chars() {
            c.insert_text(&ch.to_string());
            if ch == ' ' {
                c.markdown_block_shortcut();
            }
            if ch == '-' || ch == ' ' {
                c.markdown_divider();
            }
            c.markdown_inline_shortcut();
        }
    }

    #[test]
    fn markdown_block_triggers() {
        let cases = [
            ("- ", "<ul>\n  <li></li>\n</ul>"),
            ("+ ", "<ul>\n  <li></li>\n</ul>"),
            ("3. ", "<ol>\n  <li seq=\"3\"></li>\n</ol>"),
            ("1。 ", "<ol>\n  <li></li>\n</ol>"),
            ("【】 ", "<checkbox"),
            ("> ", "<blockquote>"),
            ("```rust ", "<pre lang=\"rust\""),
            ("--- ", "<hr/>"),
            ("*** ", "<hr/>"),
        ];
        for (input, want) in cases {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
        }
        for (input, want) in [
            ("＃ ", "<h1>"),
            ("＃＃＃ ", "<h3>"),
            ("－ ", "<ul>\n  <li></li>\n</ul>"),
            ("＋ ", "<ul>\n  <li></li>\n</ul>"),
            ("＊ ", "<ul>\n  <li></li>\n</ul>"),
            ("—— ", "<ul>\n  <li></li>\n</ul>"),
            ("1． ", "<ol>\n  <li></li>\n</ol>"),
            ("3． ", "<ol>\n  <li seq=\"3\"></li>\n</ol>"),
            ("＞ ", "<blockquote>"),
            ("｜ ", "<blockquote>"),
            ("···rust ", "<pre lang=\"rust\""),
        ] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
            assert!(!xml(&c).contains(input.trim_end()), "{input:?} -> {}", xml(&c));
        }
        for input in ["＃标题 ", "——破折号 ", "中＃ ", "1．5 ", "· ", "·· "] {
            let mut c = doc("<title>T</title><p></p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            typed(&mut c, input);
            assert_eq!(xml(&c), format!("<title>T</title>\n<p>{input}</p>\n"), "{input:?}");
        }
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        typed(&mut c, "[x] ");
        assert!(xml(&c).contains("<p>[x] </p>"), "{}", xml(&c));
    }

    #[test]
    fn bare_code_fence_inherits_remembered_lang_and_wrap() {
        crate::model::set_last_code_lang("Bash");
        crate::model::set_last_code_wrap(Some(true));

        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "``` ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { lang, wrap: true, .. }) if lang == "Bash"));
        assert_eq!(c.take_explicit_code_fence(), None);

        let mut c2 = doc("<title>T</title><p></p>");
        let b2 = id(&c2, 1);
        c2.sel = Selection::caret(Pos::new(b2, 0));
        typed(&mut c2, "```");
        assert!(c2.markdown_enter_shortcut());
        assert!(matches!(c2.kind_of(b2), Some(BlockKind::Code { lang, wrap: true, .. }) if lang == "Bash"));
        assert_eq!(c2.take_explicit_code_fence(), None);

        let mut c3 = doc("<title>T</title><p></p>");
        let b3 = id(&c3, 1);
        c3.sel = Selection::caret(Pos::new(b3, 0));
        typed(&mut c3, "```py ");
        assert!(matches!(c3.kind_of(b3), Some(BlockKind::Code { lang, wrap: true, .. }) if lang == "Python"));
        assert_eq!(c3.take_explicit_code_fence(), Some((b3, "Python".into())));

        crate::model::set_last_code_lang("");
        crate::model::set_last_code_wrap(None);
    }

    #[test]
    fn markdown_full_width_markers() {
        let mut c = doc("<title>T</title><p>a<b>bc</b></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "＃＃ ");
        assert_eq!(xml(&c), "<title>T</title>\n<h2>a<b>bc</b></h2>\n");
        c.undo();
        assert_eq!(xml(&c), "<title>T</title>\n<p>＃＃ a<b>bc</b></p>\n");
        let mut c = doc("<title>T</title><p>中文</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, "中".len()));
        typed(&mut c, "＞ ");
        assert_eq!(xml(&c), "<title>T</title>\n<p>中＞ 文</p>\n");
        let mut c = doc("<title>T</title><p>x</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "···java");
        assert!(c.markdown_enter_shortcut());
        assert!(matches!(c.kind_of(b), Some(BlockKind::Code { lang, .. }) if lang == "Java"), "{}", xml(&c));
        assert_eq!(c.text_of(b).unwrap().text, "x");
        let mut c = doc("<title>T</title><p></p>");
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        typed(&mut c, "··java");
        assert!(!c.markdown_enter_shortcut());
        let mut c = doc("<title>T</title><table><tr><td></td></tr></table>");
        let cell = c.units().into_iter().find(|u| u.id != TITLE).unwrap().id;
        c.sel = Selection::caret(Pos::new(cell, 0));
        typed(&mut c, "｜ ");
        assert_eq!(c.text_of(cell).unwrap().text, "｜ ");
    }

    #[test]
    fn markdown_in_list_and_heading() {
        let mut c = doc("<title>T</title><ul><li></li></ul>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "## ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: 2, seq_auto: false })));
        typed(&mut c, "1. ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: 2, seq_auto: true })));
    }

    #[test]
    fn multilevel_heading_shortcuts() {
        for (level, prefix) in [(2u8, "1.1. "), (3, "1.1.1. "), (4, "1.1.1.1. "), (2, "1.1。 "), (2, "1．1． ")] {
            let mut c = doc(&format!("<title>T</title><h{level}>内容</h{level}>"));
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, prefix);
            assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: l, seq_auto: true }) if *l == level), "{prefix:?}");
            assert_eq!(c.text_of(b).unwrap().text, "内容");
            assert!(c.undo());
            assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { seq_auto: false, .. })));
            assert_eq!(c.text_of(b).unwrap().text, format!("{prefix}内容"), "{prefix:?}");
            assert!(c.undo());
            assert_eq!(c.text_of(b).unwrap().text, "内容");
        }
        for prefix in ["1.1. ", "1.1.1. ", "1..1. ", "1.1 ", "1.1.2 "] {
            let mut c = doc("<title>T</title><p></p>");
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, prefix);
            assert!(matches!(c.kind_of(b), Some(BlockKind::Text)), "{prefix:?}");
            assert_eq!(c.text_of(b).unwrap().text, prefix);
        }
        let mut c = doc("<title>T</title><h2></h2>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "1. ");
        assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: 2, seq_auto: true })));
    }

    #[test]
    fn markdown_headings_keep_typed_numbers() {
        for prefix in ["1. ", "1.1. "] {
            let mut c = doc("<title>T</title><h2></h2>");
            c.markdown = true;
            let b = id(&c, 1);
            c.sel = Selection::caret(Pos::new(b, 0));
            typed(&mut c, prefix);
            assert!(matches!(c.kind_of(b), Some(BlockKind::Heading { level: 2, seq_auto: false })), "{prefix:?}");
            assert_eq!(c.text_of(b).unwrap().text, prefix);
        }
    }

    #[test]
    fn multilevel_numbering_falls_back_to_the_used_levels() {
        let mut c = doc("<title>T</title><h3></h3>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        typed(&mut c, "1.1. ");
        assert_eq!(heading_orders(&c.doc.blocks).get(&b).map(String::as_str), Some("1."));
        let mut c = doc("<title>T</title><h2 seq=\"auto\"></h2><h4></h4>");
        let ids: Vec<BlockId> = c.block_order(false).into_iter().filter(|id| matches!(c.kind_of(*id), Some(BlockKind::Heading { .. }))).collect();
        c.sel = Selection::caret(Pos::new(ids[1], 0));
        typed(&mut c, "1.1.1. ");
        let orders = heading_orders(&c.doc.blocks);
        assert_eq!(orders.get(&ids[0]).map(String::as_str), Some("1."));
        assert_eq!(orders.get(&ids[1]).map(String::as_str), Some("1.1"), "{orders:?}");
    }

    #[test]
    fn markdown_inline_rules() {
        let cases = [
            ("a __b__ ", "<b>b</b>"),
            ("a_b_c", "a_b_c"),
            ("_i_", "<em>i</em>"),
            ("***x***", "<b><em>x</em></b>"),
            ("~~s~~", "<del>s</del>"),
            ("~u~", "<u>u</u>"),
            ("`c`", "<code>c</code>"),
            ("a * x*", "a * x*"),
        ];
        for (input, want) in cases {
            let mut c = doc("<title>T</title><p></p>");
            c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
            typed(&mut c, input);
            assert!(xml(&c).contains(want), "{input:?} -> {}", xml(&c));
        }
    }

    #[test]
    fn toggle_turn_into_quote() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p>");
        let (a, b) = (id(&c, 1), id(&c, 2));
        c.toggle_turn_into(&[a, b], BlockKind::Quote);
        assert_eq!(c.doc.blocks.len(), 1);
        assert_eq!(c.doc.blocks[0].children.len(), 2);
        c.toggle_turn_into(&[a, b], BlockKind::Quote);
        assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n<p>b</p>\n");
    }

    #[test]
    fn turn_into_a_quote_across_cells_wraps_each_cells_own() {
        let mut c = doc("<title>T</title><table><tr><td><p>a</p></td><td><p>b</p><p>c</p></td></tr><tr><td><p>d</p><p>e</p></td><td><p>f</p></td></tr></table>");
        let ids = |c: &Core, cell: (usize, usize), i: usize| match &c.doc.blocks[0].kind { BlockKind::Table(t) => t.rows[cell.0][cell.1].blocks[i].id, _ => unreachable!() };
        let (b, e) = (ids(&c, (0, 1), 0), ids(&c, (1, 0), 1));
        c.turn_into(&[b, e], BlockKind::Quote);
        assert_eq!(xml(&c), "<title>T</title>\n<table>\n  <colgroup><col width=\"100\"/><col width=\"100\"/></colgroup>\n  <tbody>\n    <tr><td><p>a</p></td><td><blockquote><p>b</p></blockquote><p>c</p></td></tr>\n    <tr><td><p>d</p><blockquote><p>e</p></blockquote></td><td><p>f</p></td></tr>\n  </tbody>\n</table>\n");
    }

    #[test]
    fn heading_numbers() {
        let c = doc(concat!(
            "<title>T</title><h2 seq=\"auto\">a</h2><h4 seq=\"auto\">b</h4><h4 seq=\"auto\">c</h4>",
            "<h2 seq=\"auto\">d</h2><h2>e</h2><callout><h3 seq=\"auto\">f</h3></callout><h4 seq=\"auto\">g</h4>"
        ));
        let o = heading_orders(&c.doc.blocks);
        let n = |i| o.get(&id(&c, i)).map(String::as_str);
        assert_eq!([n(1), n(2), n(3), n(4), n(5), n(6), n(7)], [Some("1."), Some("1.1"), Some("1.2"), Some("2."), None, Some("1."), Some("2.1")]);
    }

    #[test]
    fn block_selection() {
        let mut c = doc("<title>T</title><p>a</p><ul><li>b<ul><li>c</li></ul></li></ul><p>d</p>");
        let (a, b, cc, d) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4));
        c.select_block(a);
        c.block_sel_move(true, false);
        assert_eq!(c.block_sel_ids(), vec![b]);
        c.block_sel_move(true, false);
        assert_eq!(c.block_sel_ids(), vec![d]);
        c.block_sel_move(false, true);
        assert_eq!(c.block_sel_ids(), vec![cc, d]);
        c.block_sel_horizontal(false);
        assert_eq!(c.block_sel_ids(), vec![b]);
        c.select_range(a, cc);
        assert_eq!(c.block_sel_ids(), vec![a, b]);
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>d</p>\n");
        assert_eq!(c.sel.head, Pos::new(d, 0));
    }

    #[test]
    fn select_blocks_takes_a_range() {
        let mut c = doc("<title>T</title><p>a</p><p>b</p><p>c</p><p>d</p>");
        let (a, b, cc, d) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4));
        c.select_blocks(cc, a);
        assert_eq!(c.block_sel_ids(), vec![a, b, cc]);
        c.select_blocks(TITLE, d);
        assert_eq!(c.block_sel_ids(), vec![a, b, cc]);
        c.select_blocks(b, d);
        c.delete_selected_blocks();
        assert_eq!(xml(&c), "<title>T</title>\n<p>a</p>\n");
    }

    #[test]
    fn selected_text_keeps_equations() {
        let mut c = doc("<title>T</title><p>ab</p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 1));
        let p = c.insert_equation("X_t").unwrap();
        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(b, p.offset + EQUATION.len() + 1) };
        assert_eq!(c.selected_text(), "aX_tb");
    }

    #[test]
    fn selection_to_equation() {
        let mut c = doc("<title>T</title><p>a <b>x^2</b><code>+1</code> b</p><p>c</p><pre lang=\"plaintext\"><code>y</code></pre>");
        let (b, cb, code) = (id(&c, 1), id(&c, 2), id(&c, 3));
        let before = xml(&c);
        c.sel = Selection { anchor: Pos::new(b, 7), head: Pos::new(b, 2) };
        assert_eq!(c.selection_equation_source().as_deref(), Some("x^2+1"));
        let p = c.selection_to_equation().unwrap();
        assert_eq!(p, Pos::new(b, 2));
        assert_eq!(c.equation_source(p).as_deref(), Some("x^2+1"));
        assert_eq!(c.sel, Selection::caret(Pos::new(b, 2 + EQUATION.len())));
        let after = xml(&c);
        assert!(after.contains("<p>a <b><latex>x^2+1</latex></b> b</p>"), "{after}");
        let md = crate::markdown::write_file(&c.doc, "", None);
        assert!(md.contains("a $x^2+1$ b"), "{md}");
        let back = crate::markdown::parse_file(&md, "T", None);
        assert_eq!(crate::markdown::write_file(&back, "", None), md);
        assert_eq!(back.blocks[0].text.runs.iter().find_map(|r| r.marks.inline.as_ref()?.equation().map(str::to_string)).as_deref(), Some("x^2+1"));
        for (a, h) in [(Pos::new(b, 2), Pos::new(b, 2 + EQUATION.len())), (Pos::new(b, 0), Pos::new(cb, 1)), (Pos::new(b, 1), Pos::new(b, 2)), (Pos::new(code, 0), Pos::new(code, 1))] {
            c.sel = Selection { anchor: a, head: h };
            assert!(c.selection_to_equation().is_none());
        }
        assert_eq!(xml(&c), after);
        c.undo();
        assert_eq!(xml(&c), before);
    }

    #[test]
    fn select_all_escalates() {
        let mut c = doc("<title>T</title><p>x</p><callout><p>ab</p></callout>");
        let (x, ab) = (id(&c, 1), id(&c, 2));
        let callout = c.doc.blocks[1].id;
        c.sel = Selection::caret(Pos::new(ab, 1));
        c.select_all();
        assert_eq!(c.selected_text(), "ab");
        c.select_all();
        assert_eq!(c.block_sel_ids(), vec![callout]);
        c.select_all();
        assert_eq!(c.block_sel_ids(), vec![x, callout]);
    }

    #[test]
    fn block_mode_enter() {
        let mut c = doc("<title>T</title><p>ab</p><hr/>");
        let (ab, hr) = (id(&c, 1), id(&c, 2));
        c.select_range(ab, hr);
        c.enter_from_block_sel();
        assert_eq!(c.sel.head, Pos::new(ab, 2));
        c.select_block(hr);
        c.enter_from_block_sel();
        assert_eq!(c.units().len(), 4);
    }

    #[test]
    fn words_are_moved_past_whole_words() {
        let s = "rename this file";
        assert_eq!(next_word(s, 0), 6);
        assert_eq!(next_word(s, 6), 11);
        assert_eq!(prev_word(s, 11), 7);
        assert_eq!(prev_word(s, 6), 0);
        assert_eq!(next_word("rename  this", 6), 12);
        assert_eq!(prev_word("  this", 6), 2);
        assert_eq!(next_word("中文标题", 0), 3);
        assert_eq!(prev_word("中文标题", 12), 9);
    }

    #[test]
    fn fine_grained_revisions_and_dirty_text_log() {
        let mut c = doc("<title>T</title><h1>Head</h1><p>body</p>");
        let (h1, p) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(p, 4));
        let (g0, d0, s0, toc0, cm0) = (c.generation, c.display_gen, c.struct_gen, c.toc_gen, c.comment_gen);
        c.insert_text("!");
        assert_eq!(c.generation, g0 + 1);
        assert_eq!(c.display_gen, d0 + 1);
        assert_eq!(c.struct_gen, s0, "single-block typing must not bump struct_gen");
        assert_eq!(c.toc_gen, toc0, "paragraph typing must not bump toc_gen");
        assert_eq!(c.comment_gen, cm0, "plain paragraph typing must not bump comment_gen");
        assert_eq!(c.dirty_text_log_since(d0), Some(&[(d0 + 1, p)][..]));

        c.sel = Selection::caret(Pos::new(h1, 4));
        c.insert_text("2");
        assert_eq!(c.struct_gen, s0);
        assert_eq!(c.toc_gen, toc0 + 1);
        assert_eq!(c.dirty_text_log_since(d0), Some(&[(d0 + 1, p), (d0 + 2, h1)][..]));

        c.sel = Selection::caret(Pos::new(TITLE, 1));
        c.insert_text("2");
        assert_eq!(c.struct_gen, s0);
        assert_eq!(c.toc_gen, toc0 + 2, "TITLE typing must bump toc_gen");

        c.sel = Selection { anchor: Pos::new(p, 0), head: Pos::new(p, 4) };
        let cid = c.add_comment("me", RichText::plain("note")).unwrap();
        let (s1, cm1) = (c.struct_gen, c.comment_gen);
        c.sel = Selection::caret(Pos::new(p, 2));
        c.insert_text("x");
        assert_eq!(c.struct_gen, s1);
        assert_eq!(c.comment_gen, cm1 + 1, "editing commented block must bump comment_gen");
        assert!(c.delete_comment(&cid));

        let d_before_enter = c.display_gen;
        c.enter();
        assert!(c.struct_gen > s1);
        assert_eq!(c.dirty_text_log_since(d_before_enter), None);
        assert_eq!(c.dirty_text_log_since(c.display_gen), Some(&[][..]));

        let base_d = c.display_gen;
        for _ in 0..80 {
            c.insert_text("a");
        }
        assert_eq!(c.dirty_text_log_since(base_d), None);
        let recent = c.display_gen - 5;
        assert_eq!(c.dirty_text_log_since(recent).unwrap().len(), 5);
        c.check_invariants();
    }

    #[test]
    fn composition_preview_commit_cancel_and_committed_doc() {
        let mut c = doc("<title>T</title><p>hello</p><p>世界</p>");
        let (p, p2) = (id(&c, 1), id(&c, 2));
        c.sel = Selection::caret(Pos::new(p, 5));
        let (g0, d0, s0) = (c.generation, c.display_gen, c.struct_gen);
        c.dirty = false;

        assert!(c.preview_composition(p, 5..5, "ni", None));
        assert!(c.is_composing());
        assert_eq!(c.composition_range(), Some((p, 5..7)));
        assert_eq!(c.text_of(p).unwrap().text, "helloni");
        assert_eq!(c.committed_doc().blocks[0].text.text, "hello");
        assert_eq!(c.generation, g0, "preedit must not bump generation");
        assert_eq!(c.struct_gen, s0);
        assert_eq!(c.display_gen, d0 + 1);
        assert!(!c.dirty, "preedit must not mark doc dirty");
        assert!(c.undo.is_empty());
        c.check_invariants();

        assert!(c.preview_composition(p, 5..7, "你好", Some(0..3)));
        assert_eq!(c.text_of(p).unwrap().text, "hello你好");
        assert_eq!(c.sel, Selection { anchor: Pos::new(p, 5), head: Pos::new(p, 8) });
        assert_eq!(c.committed_doc().blocks[0].text.text, "hello");
        assert_eq!(c.generation, g0);
        assert!(!c.dirty);
        c.check_invariants();

        assert!(c.cancel_composition());
        assert!(!c.is_composing());
        assert_eq!(c.text_of(p).unwrap().text, "hello");
        assert_eq!(c.generation, g0);
        assert!(!c.dirty);
        c.check_invariants();

        assert!(c.preview_composition(p, 1..4, "xyz", None));
        assert!(c.preview_composition(p, 1..4, "", None));
        assert!(!c.is_composing());
        assert_eq!(c.text_of(p).unwrap().text, "ho");
        assert_eq!(c.generation, g0 + 1);
        assert!(c.undo());
        assert_eq!(c.text_of(p).unwrap().text, "hello");

        assert!(c.preview_composition(p, 5..5, "ab", None));
        assert!(c.preview_composition(p2, 1..5, "ok", Some(0..2)));
        assert_eq!(c.text_of(p).unwrap().text, "helloab");
        assert_eq!(c.text_of(p2).unwrap().text, "ok界");
        assert!(c.finish_composition());
        assert_eq!(c.text_of(p2).unwrap().text, "ok界");
        c.check_invariants();

        c.replace_in_block(p2, 2..4, "!");
        assert_eq!(c.text_of(p2).unwrap().text, "ok!界");
        c.check_invariants();

        assert!(c.preview_composition(p, 5..7, "nihao", None));
        assert!(c.commit_composition("世界"));
        assert!(!c.is_composing());
        assert_eq!(c.text_of(p).unwrap().text, "hello世界");
        assert_eq!(c.struct_gen, s0);
        assert!(c.dirty);
        assert!(c.undo());
        assert_eq!(c.text_of(p).unwrap().text, "helloab");
        assert!(c.redo());
        assert_eq!(c.text_of(p).unwrap().text, "hello世界");
        c.check_invariants();
    }

    #[test]
    fn delete_and_restore_comment_during_composition_keeps_committed_doc_clean() {
        let mut c = doc("<title>T</title><p>alpha beta</p>");
        let p = id(&c, 1);
        c.sel = Selection { anchor: Pos::new(p, 0), head: Pos::new(p, 5) };
        let cid = c.add_comment("me", RichText::plain("note")).unwrap();
        let snap = c.comment_snapshot(&cid).unwrap();
        c.sel = Selection::caret(Pos::new(p, 10));
        assert!(c.preview_composition(p, 10..10, "ni", None));
        assert!(c.delete_comment(&cid));
        assert!(crate::comments::anchored(c.committed_doc().as_ref()).is_empty());
        c.check_invariants();
        assert!(c.cancel_composition());
        assert!(crate::comments::anchored(&c.doc).is_empty());
        c.check_invariants();

        assert!(c.preview_composition(p, 10..10, "ha", None));
        assert!(c.restore_comment(snap));
        assert!(crate::comments::anchored(c.committed_doc().as_ref()).contains(&cid));
        c.check_invariants();
        assert!(c.cancel_composition());
        assert!(crate::comments::anchored(&c.doc).contains(&cid));
        c.check_invariants();
    }

    #[test]
    fn restore_clears_stale_block_text_history_and_adopt_generations_is_monotonic() {
        let mut c = doc("<title>T</title><p>alpha</p>");
        let p = id(&c, 1);
        c.sel = Selection::caret(Pos::new(p, 5));
        c.insert_text("!");
        let other = doc("<title>Other</title><p>fresh</p>").doc;
        c.restore(other);
        assert!(!c.undo());
        assert!(!c.redo());
        assert!(!c.dirty);
        c.check_invariants();

        let mut a = doc("<title>A</title><h1>H</h1><p>x</p>");
        let pa = id(&a, 2);
        a.sel = Selection::caret(Pos::new(pa, 1));
        for _ in 0..10 { a.insert_text("a"); }
        let mut b = doc("<title>B</title><p>y</p>");
        b.adopt_generations_after(&a);
        assert!(b.generation > a.generation);
        assert!(b.display_gen > a.display_gen);
        assert!(b.struct_gen > a.struct_gen);
        assert!(b.eq_gen > a.eq_gen);
        assert!(b.toc_gen > a.toc_gen);
        assert!(b.comment_gen > a.comment_gen);
        assert_eq!(b.dirty_text_log_since(b.display_gen), Some(&[][..]));
        assert_eq!(b.dirty_text_log_since(b.display_gen - 1), None);
        b.check_invariants();
    }

    #[test]
    fn inline_equation_backspace_selects_then_deletes_regardless_of_shortcuts_or_marks() {
        let mut c = doc("<title>T</title><p>hi <latex>x+1</latex></p>");
        let b = id(&c, 1);
        c.typing.md_shortcuts = false;
        c.sel = Selection::caret(Pos::new(b, c.len_of(b)));
        c.backspace();
        assert_eq!(c.sel, Selection { anchor: Pos::new(b, 3 + EQUATION.len()), head: Pos::new(b, 3) });
        c.backspace();
        assert_eq!(c.text_of(b).unwrap().text, "hi ");

        let mut c2 = doc("<title>T</title><p></p>");
        let b2 = id(&c2, 1);
        c2.sel = Selection::caret(Pos::new(b2, 0));
        c2.insert_equation("a\rb");
        c2.backspace();
        assert_eq!(c2.sel, Selection { anchor: Pos::new(b2, EQUATION.len()), head: Pos::new(b2, 0) });
        c2.backspace();
        assert_eq!(c2.text_of(b2).unwrap().text, "");

        let mut c3 = doc("<title>T</title><p>hi <latex>x</latex></p>");
        let b3 = id(&c3, 1);
        c3.text_mut(b3).unwrap().update_marks(3..3 + EQUATION.len(), |m| m.code = true);
        c3.sel = Selection::caret(Pos::new(b3, 3 + EQUATION.len()));
        c3.backspace();
        assert_eq!(c3.sel, Selection { anchor: Pos::new(b3, 3 + EQUATION.len()), head: Pos::new(b3, 3) });
        c3.backspace();
        assert_eq!(c3.text_of(b3).unwrap().text, "hi ");
        c3.check_invariants();
    }

    #[test]
    fn annotation_ops_undo_toggle_and_non_sticky_typing() {
        let mut c = doc("<title>T</title><p>hello world</p>");
        let b = id(&c, 1);
        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(b, 5) };
        let circle = Annotation::new(AnnotationKind::Circle, Some("blue".into()));
        let d0 = c.display_gen;
        let g0 = c.generation;
        c.set_annotation(Some(circle.clone()));
        assert!(c.display_gen > d0 && c.generation > g0);
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));
        assert_eq!(c.annotation_span_at(Pos::new(b, 3)), Some((0..5, circle.clone())));
        assert_eq!(c.text_of(b).unwrap().marks_at(5).annotation, None);

        c.sel = Selection::caret(Pos::new(b, 5));
        c.insert_text("!");
        assert_eq!(c.text_of(b).unwrap().text, "hello! world");
        assert_eq!(c.annotation_span_at(Pos::new(b, 5)), Some((0..5, circle.clone())));
        assert_eq!(c.annotation_span_at(Pos::new(b, 6)), None);

        c.sel = Selection::caret(Pos::new(b, 2));
        let wavy = Annotation::new(AnnotationKind::Wavy, None);
        c.set_annotation(Some(wavy.clone()));
        assert_eq!(c.annotation_span_at(Pos::new(b, 2)), Some((0..5, wavy.clone())));

        assert!(c.undo());
        assert_eq!(c.annotation_span_at(Pos::new(b, 2)), Some((0..5, circle.clone())));

        c.sel = Selection { anchor: Pos::new(b, 0), head: Pos::new(b, 5) };
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), None);
        assert!(c.undo());
        assert_eq!(c.annotation_at_selection(), Some(circle));
        c.check_invariants();
    }

    #[test]
    fn block_text_undo_coexists_with_structural_and_comments() {
        let mut c = doc("<title>T</title><p>alpha beta</p><p>second</p>");
        let (p1, p2) = (id(&c, 1), id(&c, 2));
        c.sel = Selection { anchor: Pos::new(p1, 0), head: Pos::new(p1, 5) };
        let cid = c.add_comment("me", RichText::plain("note")).unwrap();

        c.sel = Selection::caret(Pos::new(p1, 10));
        c.insert_text("!");
        c.sel = Selection { anchor: Pos::new(p1, 6), head: Pos::new(p2, 3) };
        c.backspace();
        assert_eq!(c.doc.blocks.len(), 1);
        assert!(c.undo(), "undoing multi-block delete restores second block");
        assert_eq!(c.doc.blocks.len(), 2);
        assert_eq!(c.text_of(p1).unwrap().text, "alpha beta!");

        let snap = c.comment_snapshot(&cid).unwrap();
        assert!(c.delete_comment(&cid));
        assert!(c.restore_comment(snap));
        assert!(c.undo(), "undoing single-block insert restores text with comment anchor");
        assert_eq!(c.text_of(p1).unwrap().text, "alpha beta");
        assert!(!crate::comments::spans(&c.doc).is_empty());
    }

    #[test]
    fn hidden_cache_and_visible_text_walk_match_units() {
        let mut c = doc("<title>T</title><h1>H1</h1><p>a</p><h2>H2</h2><p>b</p><h1>H3</h1><p>c</p>");
        let (h1, a, h2, b, h3, pc) = (id(&c, 1), id(&c, 2), id(&c, 3), id(&c, 4), id(&c, 5), id(&c, 6));
        assert!(!c.is_hidden(a) && !c.is_hidden(b) && !c.is_hidden(pc));
        c.toggle_fold(h1);
        assert!(!c.is_hidden(h1));
        assert!(c.is_hidden(a) && c.is_hidden(h2) && c.is_hidden(b));
        assert!(!c.is_hidden(h3) && !c.is_hidden(pc));

        let mut walked = vec![];
        c.for_each_visible_text_block(|idx, id, _| { walked.push((idx, id)); true });
        let expected: Vec<(usize, BlockId)> = c.units().iter().enumerate().filter(|(_, u)| u.text).map(|(i, u)| (i, u.id)).collect();
        assert_eq!(walked, expected);

        c.unfold_to(b);
        assert!(!c.is_hidden(b) && !c.is_hidden(a));
    }

    #[test]
    fn backspace_after_inline_equation_selects_before_deleting() {
        let mut c = doc("<title>T</title><p>a<latex>E=mc^2</latex>b</p>");
        let b = id(&c, 1);
        let before = xml(&c);
        let undo_len = c.undo.len();
        c.sel = Selection::caret(Pos::new(b, 1 + EQUATION.len()));
        assert_eq!(c.equation_before_caret(), Some((Pos::new(b, 1), "E=mc^2".into())));
        c.backspace();
        assert_eq!(xml(&c), before);
        assert_eq!(c.undo.len(), undo_len);
        assert_eq!(c.sel, Selection { anchor: Pos::new(b, 1 + EQUATION.len()), head: Pos::new(b, 1) });
        c.backspace();
        assert_eq!(xml(&c), "<title>T</title>\n<p>ab</p>\n");
        assert_eq!(c.sel, Selection::caret(Pos::new(b, 1)));
        assert!(c.undo());
        assert_eq!(xml(&c), before);
        let mut c2 = doc("<title>T</title><p></p>");
        let b2 = id(&c2, 1);
        c2.sel = Selection::caret(Pos::new(b2, 0));
        c2.insert_equation("");
        c2.backspace();
        assert_eq!(c2.sel, Selection { anchor: Pos::new(b2, EQUATION.len()), head: Pos::new(b2, 0) });
        c2.backspace();
        assert_eq!(c2.text_of(b2).unwrap().text, "");

        let mut c3 = doc("<title>T</title><p></p>");
        let b3 = id(&c3, 1);
        c3.sel = Selection::caret(Pos::new(b3, 0));
        c3.insert_equation("a\nb");
        c3.backspace();
        assert_eq!(c3.sel, Selection { anchor: Pos::new(b3, EQUATION.len()), head: Pos::new(b3, 0) });
        c3.backspace();
        assert_eq!(c3.text_of(b3).unwrap().text, "");

        let mut c4 = doc("<title>T</title><p>x <button action=\"OpenLink\" src=\"https://example.com\">go</button></p>");
        let b4 = id(&c4, 1);
        c4.sel = Selection::caret(Pos::new(b4, c4.len_of(b4)));
        assert_eq!(c4.equation_before_caret(), None);
        c4.backspace();
        assert_eq!(c4.text_of(b4).unwrap().text, "x ");
    }

    #[test]
    fn markdown_display_equation_trigger_and_guards() {
        let mut c = doc("<title>T</title><p></p>");
        let b = id(&c, 1);
        c.sel = Selection::caret(Pos::new(b, 0));
        c.insert_text("$$");
        let p = c.markdown_display_equation().expect("triggers on $$");
        assert_eq!(p, Pos::new(b, 0));
        assert_eq!(c.sel, Selection::caret(Pos::new(b, EQUATION.len())));
        assert_eq!(c.equation_source(p).as_deref(), Some(""));
        assert_eq!(c.block(b).unwrap().align, Align::Center);
        assert_eq!(c.block(b).unwrap().kind, BlockKind::Text);
        assert!(c.undo());
        assert_eq!(xml(&c), "<title>T</title>\n<p>$$</p>\n");
        assert_eq!(c.block(b).unwrap().align, Align::Left);
        assert!(c.markdown_enter_shortcut());
        c.set_equation_source(Pos::new(b, 0), "E = mc^2");
        let md = crate::markdown::write_file(&c.doc, "", None);
        assert_eq!(md, "$$\nE = mc^2\n$$\n");
        let from_md = crate::markdown::parse_file(&md, "T", None);
        assert_eq!(crate::markdown::write_file(&from_md, "", None), md);

        let mut code = doc("<title>T</title><pre lang=\"rust\">$$</pre>");
        let cb = id(&code, 1);
        code.sel = Selection::caret(Pos::new(cb, 2));
        assert_eq!(code.markdown_display_equation(), None);
        let mut tbl = doc("<title>T</title><table><tr><td><p>$$</p></td></tr></table>");
        let cell = tbl.units().into_iter().find(|u| u.id != TITLE).unwrap().id;
        tbl.sel = Selection::caret(Pos::new(cell, 2));
        assert_eq!(tbl.markdown_display_equation(), None);
        let mut cal = doc("<title>T</title><callout><p>$$</p></callout>");
        let inside = cal.units().into_iter().find(|u| u.id != TITLE).unwrap().id;
        cal.sel = Selection::caret(Pos::new(inside, 2));
        assert_eq!(cal.markdown_display_equation(), None);
        let mut extra = doc("<title>T</title><p>$$x</p>");
        extra.sel = Selection::caret(Pos::new(id(&extra, 1), 2));
        assert_eq!(extra.markdown_display_equation(), None);
        let mut off = doc("<title>T</title><p>$$</p>");
        off.typing.md_shortcuts = false;
        off.sel = Selection::caret(Pos::new(id(&off, 1), 2));
        assert_eq!(off.markdown_display_equation(), None);
    }

    #[test]
    fn copy_preserves_ordered_list_numbers_and_markdown_table_pipes() {
        use crate::editor::table_ops::{CellSel, CellSelKind};
        let mut c = doc("<title>T</title><ol><li>first</li><li>second</li><li>third</li></ol>");
        let b1 = id(&c, 1);
        let b2 = id(&c, 2);
        let b3 = id(&c, 3);
        c.sel = Selection { anchor: Pos::new(b2, 0), head: Pos::new(b3, 5) };
        assert_eq!(c.copied().unwrap().0, "2. second\n3. third");
        c.sel = Selection { anchor: Pos::new(b1, 1), head: Pos::new(b1, 4) };
        assert_eq!(c.copied().unwrap().0, "irs");
        c.select_blocks(b1, b2);
        assert_eq!(c.copied().unwrap().0, "1. first\n2. second");

        let mut tc = doc(
            "<title>T</title><table><thead><tr><th><p>Name</p></th><th><p>Role</p></th><th><p>Note</p></th></tr></thead>\
             <tbody><tr><td><p>Alice</p></td><td><p>Dev</p></td><td><p>a|b</p></td></tr>\
             <tr><td><p>Bob</p></td><td><p>PM</p></td><td><p>ok</p></td></tr></tbody></table>",
        );
        let tid = tc.doc.blocks[0].id;
        tc.select_cells(CellSel { table: tid, anchor: (0, 0), head: (1, 1), kind: CellSelKind::Range });
        assert_eq!(tc.copied().unwrap().0, "| Name | Role |\n| --- | --- |\n| Alice | Dev |");
        tc.cell_sel = None;
        tc.select_blocks(tid, tid);
        assert_eq!(tc.copied().unwrap().0, "| Name | Role | Note |\n| --- | --- | --- |\n| Alice | Dev | a\\|b |\n| Bob | PM | ok |");
        tc.clear_block_sel();
        let us = tc.units();
        let c00 = us[1].id;
        let c11 = us[5].id;
        tc.sel = Selection { anchor: Pos::new(c00, 0), head: Pos::new(c11, 3) };
        assert_eq!(tc.copied().unwrap().0, "| Name | Role | Note |\n| --- | --- | --- |\n| Alice | Dev |  |");
        tc.sel = Selection { anchor: Pos::new(c00, 0), head: Pos::new(c00, 4) };
        assert_eq!(tc.copied().unwrap().0, "Name");
    }

    #[test]
    fn annotation_at_selection_handles_cell_sel_and_block_sel() {
        use crate::editor::table_ops::{CellSel, CellSelKind};
        let mut c = doc("<title>T</title><p>outside</p><table><tr><td><p>a</p></td><td><p>b</p></td></tr><tr><td><p></p></td><td><p>d</p></td></tr></table><p>tail</p>");
        let tbl = c.doc.blocks[1].id;
        let circle = Annotation::new(AnnotationKind::Circle, Some("blue".into()));

        c.cell_sel = Some(CellSel { table: tbl, anchor: (0, 0), head: (0, 1), kind: CellSelKind::Range });
        assert_eq!(c.annotation_at_selection(), None);
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));

        c.cell_sel = Some(CellSel { table: tbl, anchor: (0, 0), head: (1, 0), kind: CellSelKind::Range });
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));

        c.cell_sel = Some(CellSel { table: tbl, anchor: (0, 0), head: (1, 1), kind: CellSelKind::Range });
        assert_eq!(c.annotation_at_selection(), None);

        c.cell_sel = Some(CellSel { table: tbl, anchor: (0, 0), head: (0, 1), kind: CellSelKind::Range });
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), None);

        c.cell_sel = None;
        let (p1, p2) = (c.doc.blocks[0].id, c.doc.blocks[2].id);
        c.select_blocks(p1, p1);
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));
        c.select_blocks(p1, p2);
        assert_eq!(c.annotation_at_selection(), None);
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));
        c.clear_annotation();
        assert_eq!(c.annotation_at_selection(), None);
        c.check_invariants();
    }

    #[test]
    fn collapsed_caret_annotation_and_internal_boundary_typing() {
        let mut c = doc("<title>T</title><p>abc </p>");
        let b = id(&c, 1);
        let circle = Annotation::new(AnnotationKind::Circle, Some("red".into()));
        c.sel = Selection::caret(Pos::new(b, 4));
        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));
        for ch in ["h", "e", "l", "l", "o"] {
            c.insert_text(ch);
        }
        assert_eq!(c.text_of(b).unwrap().text, "abc hello");
        assert_eq!(c.annotation_span_at(Pos::new(b, 4 + 5)), Some((4..9, circle.clone())));
        assert_eq!(c.annotation_at_selection(), Some(circle.clone()));

        c.toggle_annotation(circle.clone());
        assert_eq!(c.annotation_at_selection(), None);
        assert_eq!(c.annotation_span_at(Pos::new(b, 6)), Some((4..9, circle.clone())));
        c.insert_text("!");
        assert_eq!(c.text_of(b).unwrap().text, "abc hello!");
        assert_eq!(c.annotation_span_at(Pos::new(b, 9)), Some((4..9, circle.clone())));
        assert_eq!(c.annotation_span_at(Pos::new(b, 10)), None);

        let mut c2 = doc("<title>T</title><p><b>hello</b> world</p>");
        let b2 = id(&c2, 1);
        c2.sel = Selection { anchor: Pos::new(b2, 0), head: Pos::new(b2, 11) };
        c2.set_annotation(Some(circle.clone()));
        let cid = c2.add_comment("me", RichText::plain("note")).unwrap();
        c2.sel = Selection::caret(Pos::new(b2, 5));
        c2.pending_marks = None;
        c2.insert_text("!");
        assert_eq!(c2.text_of(b2).unwrap().text, "hello! world");
        assert_eq!(c2.annotation_span_at(Pos::new(b2, 6)), Some((0..12, circle)));
        let spans = crate::comments::spans(&c2.doc);
        let c_ranges: Vec<_> = spans.into_iter().filter(|s| s.id == cid).filter_map(|s| s.range).collect();
        assert_eq!(c_ranges, vec![0..12]);
        c2.check_invariants();
    }

    #[test]
    fn copy_paste_text_and_code_preserves_both() {
        let mut c = doc("<title>标题文字</title><pre lang=\"rust\"><code>fn main() {}</code></pre><p></p>");
        let code_id = id(&c, 1);
        let empty_id = id(&c, 2);
        c.sel = Selection { anchor: Pos::new(TITLE, 0), head: Pos::new(code_id, 12) };
        let (_, blocks) = c.copied().expect("copied blocks");
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert!(matches!(blocks[0].kind, BlockKind::Text) && blocks[0].text.text == "标题文字");
        assert!(matches!(blocks[1].kind, BlockKind::Code { .. }) && blocks[1].text.text == "fn main() {}");
        c.sel = Selection::caret(Pos::new(empty_id, 0));
        c.paste_blocks(blocks);
        assert_eq!(c.doc.blocks.len(), 3);
        assert_eq!(c.doc.blocks[1].text.text, "标题文字");
        assert!(matches!(c.doc.blocks[2].kind, BlockKind::Code { .. }));
        c.check_invariants();

        let mut c2 = doc("<title>T</title><p>前面说明</p><pre lang=\"python\"><code>print(1)</code></pre><p></p>");
        let p_id = id(&c2, 1);
        let py_id = id(&c2, 2);
        let dst_id = id(&c2, 3);
        for (anchor, head) in [(Pos::new(p_id, 0), Pos::new(py_id, 8)), (Pos::new(py_id, 8), Pos::new(p_id, 0))] {
            c2.clear_block_sel();
            c2.sel = Selection { anchor, head };
            let (_, copied) = c2.copied().unwrap();
            assert_eq!(copied.len(), 2);
            assert!(matches!(copied[0].kind, BlockKind::Text) && copied[0].text.text == "前面说明");
            assert!(matches!(copied[1].kind, BlockKind::Code { .. }) && copied[1].text.text == "print(1)");
        }
        c2.select_blocks(p_id, py_id);
        let (_, copied) = c2.copied().unwrap();
        c2.clear_block_sel();
        c2.sel = Selection::caret(Pos::new(dst_id, 0));
        c2.paste_blocks(copied);
        assert_eq!(c2.doc.blocks.len(), 4);
        assert_eq!(c2.doc.blocks[2].text.text, "前面说明");
        assert!(matches!(c2.doc.blocks[3].kind, BlockKind::Code { .. }));
        c2.check_invariants();

        let mut c3 = doc("<title>T</title><p>old text</p><pre lang=\"rust\"><code>old_code()</code></pre>");
        let t3 = id(&c3, 1);
        let code3 = id(&c3, 2);
        c3.sel = Selection { anchor: Pos::new(t3, 0), head: Pos::new(code3, 10) };
        assert_eq!(c3.paste_target_block(), t3);
        c3.paste_markdown("新说明\n```python\nprint(42)\n```");
        assert_eq!(c3.doc.blocks.len(), 2, "{:?}", c3.doc.blocks);
        assert!(matches!(c3.doc.blocks[0].kind, BlockKind::Text) && c3.doc.blocks[0].text.text == "新说明");
        assert!(matches!(&c3.doc.blocks[1].kind, BlockKind::Code { lang, .. } if lang == "Python"));
        assert_eq!(c3.doc.blocks[1].text.text, "print(42)");
        c3.check_invariants();
    }

    #[test]
    fn paste_heading_does_not_turn_following_text_into_heading() {
        let mut c = doc("<title>T</title><p>已有正文</p>");
        let p = id(&c, 1);
        c.sel = Selection::caret(Pos::new(p, 0));
        c.paste_blocks(vec![Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("二级标题"))]);
        assert_eq!(xml(&c), "<title>T</title>\n<h2>二级标题</h2>\n<p>已有正文</p>\n");
        c.check_invariants();

        let mut c2 = doc("<title>T</title><p>前后</p>");
        let p2 = id(&c2, 1);
        c2.sel = Selection::caret(Pos::new(p2, "前".len()));
        c2.paste_blocks(vec![Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("标题"))]);
        assert_eq!(xml(&c2), "<title>T</title>\n<p>前</p>\n<h2>标题</h2>\n<p>后</p>\n");
        c2.check_invariants();

        let mut c3 = doc("<title>T</title><p></p>");
        c3.sel = Selection::caret(Pos::new(id(&c3, 1), 0));
        c3.paste_markdown("## 二级标题\n第一段\n第二段\n──────────");
        assert!(matches!(c3.doc.blocks[0].kind, BlockKind::Heading { level: 2, .. }) && c3.doc.blocks[0].text.text == "二级标题", "{:?}", c3.doc.blocks);
        assert!(c3.doc.blocks[1..].iter().all(|b| matches!(b.kind, BlockKind::Text)), "{:?}", c3.doc.blocks);
        c3.check_invariants();

        let mut c4 = doc("<title>T</title><p></p>");
        c4.sel = Selection::caret(Pos::new(id(&c4, 1), 0));
        c4.paste_markdown("### 三级标题\u{2028}第一段\u{2028}第二段");
        assert_eq!(xml(&c4), "<title>T</title>\n<h3>三级标题</h3>\n<p>第一段</p>\n<p>第二段</p>\n");
        c4.check_invariants();

        let mut c5 = doc("<title>T</title><h2>旧标题</h2><p>旧正文</p>");
        let h5 = id(&c5, 1);
        let p5 = id(&c5, 2);
        c5.sel = Selection { anchor: Pos::new(h5, 0), head: Pos::new(p5, c5.len_of(p5)) };
        c5.paste_blocks(vec![
            Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("新标题")),
            Block::text("新正文"),
        ]);
        assert_eq!(xml(&c5), "<title>T</title>\n<h2>新标题</h2>\n<p>新正文</p>\n");
        c5.check_invariants();
    }

    #[test]
    fn paste_attachment_replaces_empty_line_without_blank_line() {
        let make_file = |name: &str| {
            Block::new(
                BlockKind::File(FileBlock { src_kind: "path".into(), src: format!(".assets/files/{name}"), name: name.into(), view: FileView::Card }),
                RichText::default(),
            )
        };
        let mut c = doc("<title>T</title><pre lang=\"rust\"><code>fn main() {}</code></pre><p></p>");
        let empty = id(&c, 2);
        c.sel = Selection::caret(Pos::new(empty, 0));
        c.paste_blocks(vec![make_file("report.pdf")]);
        assert_eq!(c.doc.blocks.len(), 2, "{:?}", c.doc.blocks);
        assert!(matches!(c.doc.blocks[0].kind, BlockKind::Code { .. }));
        assert!(matches!(&c.doc.blocks[1].kind, BlockKind::File(f) if f.name == "report.pdf"));
        assert_eq!(c.sel.head, Pos::new(c.doc.blocks[1].id, 0));
        c.check_invariants();

        c.paste_blocks(vec![make_file("second.zip")]);
        assert_eq!(c.doc.blocks.len(), 3, "{:?}", c.doc.blocks);
        assert!(matches!(&c.doc.blocks[2].kind, BlockKind::File(f) if f.name == "second.zip"));
        c.check_invariants();

        let mut c2 = doc("<title>T</title><pre lang=\"rust\"><code>fn main() {}</code></pre><p></p>");
        let empty2 = id(&c2, 2);
        c2.replace_empty_or_insert_at(vec![make_file("fallback.pdf")], empty2, DropPlace::After);
        assert_eq!(c2.doc.blocks.len(), 2, "{:?}", c2.doc.blocks);
        assert!(matches!(c2.doc.blocks[0].kind, BlockKind::Code { .. }));
        assert!(matches!(&c2.doc.blocks[1].kind, BlockKind::File(f) if f.name == "fallback.pdf"));
        c2.check_invariants();
    }

    #[test]
    fn delete_empty_line_below_code_block_and_before_attachment() {
        let src = "<title>T</title><pre lang=\"rust\"><code>let x = 1;</code></pre><p></p><source href=\"a.pdf\" name=\"a.pdf\"/>";
        let mut c = doc(src);
        let code_id = id(&c, 1);
        let empty_id = id(&c, 2);
        let file_id = id(&c, 3);
        c.sel = Selection::caret(Pos::new(empty_id, 0));
        c.backspace();
        assert_eq!(c.doc.blocks.len(), 2, "{}", xml(&c));
        assert_eq!(c.doc.blocks[0].id, code_id);
        assert_eq!(c.doc.blocks[1].id, file_id);
        assert_eq!(c.sel.head, Pos::new(code_id, c.len_of(code_id)));
        c.check_invariants();
        assert!(c.undo());
        assert_eq!(c.doc.blocks.len(), 3, "{}", xml(&c));
        assert_eq!(c.sel.head, Pos::new(empty_id, 0));

        c.delete_forward();
        assert_eq!(c.doc.blocks.len(), 2, "{}", xml(&c));
        assert_eq!(c.doc.blocks[0].id, code_id);
        assert_eq!(c.doc.blocks[1].id, file_id);
        assert_eq!(c.sel.head, Pos::new(file_id, 0));
        c.check_invariants();
        assert!(c.undo());
        assert_eq!(c.doc.blocks.len(), 3, "{}", xml(&c));

        let mut c2 = doc("<title>T</title><pre lang=\"rust\"><code>let x = 1;</code></pre><p></p>");
        let code2 = id(&c2, 1);
        let empty2 = id(&c2, 2);
        c2.sel = Selection::caret(Pos::new(empty2, 0));
        c2.backspace();
        assert_eq!(c2.doc.blocks.len(), 1, "{}", xml(&c2));
        assert_eq!(c2.sel.head, Pos::new(code2, c2.len_of(code2)));
        c2.check_invariants();

        let mut c3 = doc("<title>T</title><pre lang=\"rust\"><code>let x = 1;</code></pre><p>keep</p>");
        let code3 = id(&c3, 1);
        let keep3 = id(&c3, 2);
        c3.sel = Selection::caret(Pos::new(keep3, 0));
        c3.backspace();
        assert_eq!(c3.doc.blocks.len(), 2, "{}", xml(&c3));
        assert_eq!(c3.doc.blocks[1].text.text, "keep");
        assert_eq!(c3.sel.head, Pos::new(code3, c3.len_of(code3)));
        c3.check_invariants();

        let mut c4 = doc("<title>T</title><p></p><pre lang=\"rust\"><code>let x = 1;</code></pre>");
        let empty4 = id(&c4, 1);
        let code4 = id(&c4, 2);
        c4.sel = Selection::caret(Pos::new(empty4, 0));
        c4.delete_forward();
        assert_eq!(c4.doc.blocks.len(), 1, "{}", xml(&c4));
        assert_eq!(c4.sel.head, Pos::new(code4, 0));
        c4.check_invariants();
    }

    #[test]
    fn toggle_mark_on_select_all_and_tables_with_empty_cells_can_turn_off() {
        use super::super::table_ops::{CellSel, CellSelKind};
        let mut c = doc(
            "<title>T</title><p>第一段</p><p></p><blockquote><p>引用内</p></blockquote><ul><li>父项<ul><li>子项</li></ul></li></ul><pre lang=\"php\"><code>&lt;?php $a = 1;</code></pre><table><tbody><tr><td><p>表1</p></td><td><p></p></td></tr><tr><td><p></p></td><td><p>表2</p></td></tr></tbody></table>",
        );
        c.sel = Selection::caret(Pos::new(id(&c, 1), 0));
        c.select_all();
        c.select_all();
        assert!(c.in_block_mode());

        assert!(!c.mark_active(|m| m.bold));
        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        assert!(c.mark_active(|m| m.bold), "{}", xml(&c));
        let bold_xml = xml(&c);
        assert!(bold_xml.contains("<p><b>第一段</b></p>"), "{bold_xml}");
        assert!(bold_xml.contains("<p><b>引用内</b></p>"), "{bold_xml}");
        assert!(bold_xml.contains("<li><b>子项</b></li>"), "{bold_xml}");
        assert!(bold_xml.contains("<td><p><b>表1</b></p></td>"), "{bold_xml}");
        assert!(bold_xml.contains("<td><p><b>表2</b></p></td>"), "{bold_xml}");
        assert!(bold_xml.contains("<code>&lt;?php $a = 1;</code>"), "{bold_xml}");

        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        assert!(!c.mark_active(|m| m.bold), "{}", xml(&c));
        let plain_xml = xml(&c);
        assert!(!plain_xml.contains("<b>"), "{plain_xml}");
        c.check_invariants();

        c.toggle_mark(|m| m.strike, |m, v| m.strike = v);
        assert!(c.mark_active(|m| m.strike), "{}", xml(&c));
        assert!(xml(&c).contains("<del>第一段</del>") && xml(&c).contains("<del>表2</del>"), "{}", xml(&c));
        c.toggle_mark(|m| m.strike, |m, v| m.strike = v);
        assert!(!c.mark_active(|m| m.strike), "{}", xml(&c));
        assert!(!xml(&c).contains("<del>"), "{}", xml(&c));
        c.check_invariants();

        let table_id = c.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::Table(_))).unwrap().id;
        c.select_cells(CellSel { table: table_id, anchor: (0, 0), head: (1, 1), kind: CellSelKind::Range });
        assert!(!c.mark_active(|m| m.bold));
        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        assert!(c.mark_active(|m| m.bold), "{}", xml(&c));
        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        assert!(!c.mark_active(|m| m.bold), "{}", xml(&c));
        assert!(!xml(&c).contains("<b>"), "{}", xml(&c));

        c.toggle_mark(|m| m.strike, |m, v| m.strike = v);
        assert!(c.mark_active(|m| m.strike), "{}", xml(&c));
        c.toggle_mark(|m| m.strike, |m, v| m.strike = v);
        assert!(!c.mark_active(|m| m.strike), "{}", xml(&c));
        assert!(!xml(&c).contains("<del>"), "{}", xml(&c));

        c.select_cells(CellSel { table: table_id, anchor: (0, 1), head: (0, 1), kind: CellSelKind::Range });
        assert!(!c.mark_active(|m| m.bold));
        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        assert!(!c.mark_active(|m| m.bold));
        c.check_invariants();
    }

    #[test]
    fn format_painter_copies_inline_marks_excluding_code_link_comment_and_paints_in_one_undo() {
        let mut c = doc("<title>T</title><p><b><i><u><del><span text-color=\"red\" background-color=\"light-yellow\"><a href=\"https://x.y\"><code>styled</code></a></span></del></u></i></b></p><p>plain target <a href=\"https://keep.me\">link</a></p>");
        let b0 = id(&c, 1);
        let b1 = id(&c, 2);
        c.sel = Selection { anchor: Pos::new(b0, 0), head: Pos::new(b0, 6) };
        let _cid = c.add_comment("me", RichText::plain("note")).unwrap();

        c.sel = Selection { anchor: Pos::new(b0, 0), head: Pos::new(b0, 3) };
        let fmt = c.pick_format().expect("should pick partial inline format");
        assert!(fmt.bold && fmt.italic && fmt.underline && fmt.strike);
        assert_eq!(fmt.text_color, Some(ColorName("red".into())));
        assert_eq!(fmt.bg_color, Some(ColorName("light-yellow".into())));
        assert_eq!(fmt.block_kind, None);

        let before_undo = c.undo.len();
        c.sel = Selection { anchor: Pos::new(b1, 0), head: Pos::new(b1, 17) };
        assert!(c.paint_format(&fmt));
        assert_eq!(c.undo.len(), before_undo + 1);
        let t1 = c.text_of(b1).unwrap();
        assert!(t1.all_marks(0..17, |m| m.bold && m.italic && m.underline && m.strike));
        assert!(t1.all_marks(0..17, |m| m.text_color == Some(ColorName("red".into())) && m.bg_color == Some(ColorName("light-yellow".into()))));
        assert!(t1.all_marks(0..17, |m| !m.code && m.comments.is_empty()));
        assert!(t1.all_marks(13..17, |m| m.link.as_deref() == Some("https://keep.me")));

        assert!(c.undo());
        let restored = c.text_of(b1).unwrap();
        assert!(restored.all_marks(0..17, |m| !m.bold && !m.italic && m.text_color.is_none() && m.bg_color.is_none()));
        assert!(restored.all_marks(13..17, |m| m.link.as_deref() == Some("https://keep.me")));
        c.check_invariants();
    }

    #[test]
    fn format_painter_whole_block_paints_heading_and_list_in_single_undo() {
        let mut c = doc("<title>T</title><h2><b>Heading</b></h2><ul><li><i>Item</i></li></ul><p>alpha beta</p><p>gamma</p>");
        let h2 = id(&c, 1);
        let li = id(&c, 2);
        let p1 = id(&c, 3);
        let p2 = id(&c, 4);

        c.sel = Selection { anchor: Pos::new(h2, 0), head: Pos::new(h2, 7) };
        let h_fmt = c.pick_format().expect("whole heading picked");
        assert_eq!(h_fmt.block_kind, Some(PaintedBlockKind::Heading(2)));
        assert!(h_fmt.bold);

        c.sel = Selection::caret(Pos::new(p1, 2));
        let undo_before = c.undo.len();
        assert!(c.paint_format(&h_fmt));
        assert_eq!(c.undo.len(), undo_before + 1);
        assert!(matches!(c.kind_of(p1), Some(BlockKind::Heading { level: 2, .. })));
        assert!(c.text_of(p1).unwrap().all_marks(0..5, |m| m.bold));
        assert!(c.text_of(p1).unwrap().all_marks(6..10, |m| !m.bold));

        assert!(c.undo());
        assert!(matches!(c.kind_of(p1), Some(BlockKind::Text)));
        assert!(c.text_of(p1).unwrap().all_marks(0..10, |m| !m.bold));

        c.select_block(li);
        let list_fmt = c.pick_format().expect("block_sel list picked");
        assert_eq!(list_fmt.block_kind, Some(PaintedBlockKind::Bullet));
        assert!(list_fmt.italic);
        c.select_blocks(p1, p2);
        let undo_before2 = c.undo.len();
        assert!(c.paint_format(&list_fmt));
        assert_eq!(c.undo.len(), undo_before2 + 1);
        assert!(matches!(c.kind_of(p1), Some(BlockKind::Bullet)));
        assert!(matches!(c.kind_of(p2), Some(BlockKind::Bullet)));
        assert!(c.text_of(p1).unwrap().all_marks(0..10, |m| m.italic));
        assert!(c.text_of(p2).unwrap().all_marks(0..5, |m| m.italic));
        assert!(c.undo());
        assert!(matches!(c.kind_of(p1), Some(BlockKind::Text)));
        assert!(matches!(c.kind_of(p2), Some(BlockKind::Text)));
        c.check_invariants();
    }

    #[test]
    fn format_painter_heading_onto_folded_list_resets_folded_flag() {
        let mut c = doc("<title>T</title><h2>Head</h2><ul><li folded=\"true\">Parent<ul><li>Child</li></ul></li></ul><p>After</p>");
        let h2 = c.doc.blocks[0].id;
        let li = c.doc.blocks[1].id;
        let after = c.doc.blocks[2].id;
        c.sel = Selection { anchor: Pos::new(h2, 0), head: Pos::new(h2, 4) };
        let h2_fmt = c.pick_format().expect("h2 format");
        c.sel = Selection::caret(Pos::new(li, 1));
        assert!(c.paint_format(&h2_fmt));
        assert!(matches!(c.kind_of(li), Some(BlockKind::Heading { level: 2, .. })));
        assert!(!c.block(li).unwrap().folded, "switching bullet to heading must reset folded");
        assert!(!c.is_hidden(after), "following paragraph must not become hidden");
        c.check_invariants();
    }

    #[test]
    fn multi_enter_handles_folded_headings_and_same_block_code_or_title_offsets() {
        let mut c = doc("<title>abcdef</title><h2 folded=\"true\">Head</h2><p>Hidden</p><h2>Visible</h2><pre lang=\"rust\"><code>one two three</code></pre>");
        let h2 = c.doc.blocks[0].id;
        let hidden = c.doc.blocks[1].id;
        let code = c.doc.blocks[3].id;

        c.sel = Selection::caret(Pos::new(h2, 4));
        assert!(c.add_cursor(Pos::new(code, 3)));
        assert!(c.add_cursor(Pos::new(code, 7)));
        c.enter();
        c.check_invariants();
        assert!(c.is_hidden(hidden));
        assert_eq!(c.text_of(code).unwrap().text, "one\n two\n three");
        assert!(!c.is_hidden(c.sel.head.block));
        assert!(c.extra_sels.iter().all(|s| !c.is_hidden(s.head.block)));
        assert!(c.undo());
        c.check_invariants();

        c.set_multi_selections(
            Selection { anchor: Pos::new(TITLE, 1), head: Pos::new(TITLE, 3) },
            vec![
                Selection { anchor: Pos::new(TITLE, 4), head: Pos::new(TITLE, 6) },
                Selection { anchor: Pos::new(code, 0), head: Pos::new(code, 3) },
                Selection::caret(Pos::new(code, 7)),
            ],
        );
        c.enter();
        c.check_invariants();
        assert_eq!(c.doc.title.text, "ad");
        assert_eq!(c.sel, Selection::caret(Pos::new(TITLE, 1)));
        assert!(c.extra_sels.contains(&Selection::caret(Pos::new(TITLE, 2))));
        assert_eq!(c.text_of(code).unwrap().text, "\n two\n three");
        assert!(c.extra_sels.contains(&Selection::caret(Pos::new(code, 1))));
        assert!(c.extra_sels.contains(&Selection::caret(Pos::new(code, 6))));
        assert!(c.undo());
        c.check_invariants();
    }

    #[test]
    fn fold_and_code_fold_drop_hidden_extra_cursors() {
        let mut c = doc("<title>T</title><h2>H</h2><p>Child</p><pre lang=\"rust\"><code>fn a() {}</code></pre>");
        let h2 = c.doc.blocks[0].id;
        let p = c.doc.blocks[1].id;
        let code = c.doc.blocks[2].id;

        c.sel = Selection::caret(Pos::new(h2, 0));
        assert!(c.add_cursor(Pos::new(p, 2)));
        c.toggle_fold(h2);
        c.check_invariants();
        assert!(!c.has_extra_cursors());
        assert!(c.is_hidden(p));

        c.toggle_fold(h2);
        c.sel = Selection::caret(Pos::new(h2, 0));
        assert!(c.add_cursor(Pos::new(code, 3)));
        assert!(c.set_code_folded(code, true));
        c.check_invariants();
        assert!(!c.has_extra_cursors());
    }

    #[test]
    fn multi_cursor_add_merge_cmd_d_edit_backspace_delete_move_paste_and_single_undo() {
        let mut c = doc("<title>T</title><p>foo bar foo</p><p>baz foo end</p><p>foo</p>");
        let b1 = id(&c, 1);
        let b2 = id(&c, 2);
        let b3 = id(&c, 3);

        c.sel = Selection::caret(Pos::new(b1, 0));
        assert!(c.add_cursor(Pos::new(b2, 4)));
        assert!(c.add_cursor(Pos::new(b3, 0)));
        assert_eq!(c.extra_sels.len(), 2);
        assert!(c.add_cursor(Pos::new(b1, 0)));
        assert_eq!(c.extra_sels.len(), 1);
        assert!(c.add_cursor(Pos::new(b2, 4)));
        assert!(!c.has_extra_cursors());
        assert!(!c.add_cursor(c.sel.head));
        assert!(c.add_cursor(Pos::new(b1, 0)));
        assert!(c.clear_extra_cursors());
        assert!(!c.has_extra_cursors());

        c.sel = Selection::caret(Pos::new(b1, 1));
        assert!(c.select_next_occurrence());
        assert_eq!(c.sel, Selection { anchor: Pos::new(b1, 0), head: Pos::new(b1, 3) });
        assert!(c.select_next_occurrence());
        assert!(c.select_next_occurrence());
        assert!(c.select_next_occurrence());
        assert!(!c.select_next_occurrence());
        assert_eq!(c.all_selections().len(), 4);

        let copied = c.copied().expect("multi copy");
        assert_eq!(copied.0, "foo\nfoo\nfoo\nfoo");

        let undo_before = c.undo.len();
        c.insert_text("qux");
        assert_eq!(c.undo.len(), undo_before + 1);
        assert_eq!(c.text_of(b1).unwrap().text, "qux bar qux");
        assert_eq!(c.text_of(b2).unwrap().text, "baz qux end");
        assert_eq!(c.text_of(b3).unwrap().text, "qux");

        c.backspace();
        assert_eq!(c.text_of(b1).unwrap().text, "qu bar qu");
        assert_eq!(c.text_of(b2).unwrap().text, "baz qu end");
        assert_eq!(c.text_of(b3).unwrap().text, "qu");

        c.move_left(false);
        c.delete_forward();
        assert_eq!(c.text_of(b1).unwrap().text, "q bar q");
        assert_eq!(c.text_of(b2).unwrap().text, "baz q end");
        assert_eq!(c.text_of(b3).unwrap().text, "q");

        c.paste_text("1\n2\n3\n4");
        assert_eq!(c.text_of(b1).unwrap().text, "q1 bar q2");
        assert_eq!(c.text_of(b2).unwrap().text, "baz q3 end");
        assert_eq!(c.text_of(b3).unwrap().text, "q4");

        c.paste_text("!");
        assert_eq!(c.text_of(b1).unwrap().text, "q1! bar q2!");
        assert_eq!(c.text_of(b2).unwrap().text, "baz q3! end");
        assert_eq!(c.text_of(b3).unwrap().text, "q4!");

        assert!(c.undo());
        assert_eq!(c.text_of(b1).unwrap().text, "q1 bar q2");
        assert!(c.undo());
        assert_eq!(c.text_of(b1).unwrap().text, "q bar q");
        assert!(c.undo());
        assert_eq!(c.text_of(b1).unwrap().text, "qu bar qu");
        assert!(c.undo());
        assert_eq!(c.text_of(b1).unwrap().text, "qux bar qux");
        assert!(c.undo());
        assert_eq!(c.text_of(b1).unwrap().text, "foo bar foo");
        assert_eq!(c.text_of(b2).unwrap().text, "baz foo end");
        assert_eq!(c.text_of(b3).unwrap().text, "foo");

        assert!(c.set_column_selection(b1, b3, 0..2));
        assert_eq!(c.all_selections().len(), 3);
        c.move_down(false);
        c.move_up(false);
        c.move_right(false);
        assert!(c.clear_extra_cursors());
        assert!(!c.has_extra_cursors());
        c.check_invariants();
    }

    #[test]
    fn perf_trail_edit_trail_structural_hint_doc_copy_slow_copy_and_append_loaded() {
        let mut c = doc("<title>Doc</title><h1>Head</h1><p>one</p><p>two</p><p>three</p>");
        let p1 = id(&c, 2);
        let p2 = id(&c, 3);
        let g0 = c.generation;

        c.sel = Selection::caret(Pos::new(p1, 3));
        c.insert_text("!");
        assert_eq!(c.text_edits_since(g0), Some(&[p1][..]));
        let ch_text = c.changes_since(g0).expect("text change");
        assert_eq!(ch_text.ids, vec![p1]);
        assert!(!ch_text.shape);

        assert_eq!(c.committed_doc().as_ref(), &c.doc);

        let g1 = c.generation;
        c.sel = Selection::caret(Pos::new(p2, 3));
        c.enter();
        let ch_struct = c.changes_since(g1).expect("hinted structural change");
        assert!(ch_struct.shape && !ch_struct.headings);
        assert!(!ch_struct.ids.is_empty());

        let g2 = c.generation;
        c.insert_text("new");
        let committed = c.committed_doc();
        let mut slow = super::perf_trail::SlowCopy::start(committed.as_ref(), c.generation);
        let copy = loop {
            match slow.copy_some(committed.as_ref(), c.generation, Duration::ZERO) {
                super::perf_trail::Copying::More(next) => slow = next,
                super::perf_trail::Copying::Done(done) => break done,
                super::perf_trail::Copying::Changed(_) => panic!("unexpected change during slow copy"),
            }
        };
        assert_eq!(&copy, &c.doc);
        assert!(c.text_edits_since(g2).is_some());

        let undo_before = c.undo.len();
        c.dirty = false;
        let tail = vec![Block::text("tail1"), Block::text("tail2")];
        c.append_loaded(tail.clone());
        assert_eq!(c.undo.len(), undo_before);
        assert!(!c.dirty);
        assert_eq!(c.doc.blocks.last().unwrap().text.text, "tail2");
        let len_after_first = c.doc.blocks.len();
        let gen_after_first = c.generation;
        c.append_loaded(tail);
        assert_eq!(c.doc.blocks.len(), len_after_first);
        assert_eq!(c.generation, gen_after_first);
        c.check_invariants();
    }

    #[test]
    fn append_loaded_preserves_tail_across_full_snapshot_undo_and_redo() {
        let b0 = Block::text("alpha");
        let b1 = Block::text("beta");
        let b0_id = b0.id;
        let mut c = Core::new(Document { title: RichText::plain("Long"), blocks: vec![b0, b1], ..Default::default() });
        c.markdown = true;
        c.sel = Selection::caret(Pos::new(b0_id, 5));
        c.insert_text("!");
        c.enter();
        c.insert_text("second");
        c.enter();
        c.insert_text("third");
        assert!(c.undo());
        assert!(!c.redo.is_empty());

        let tail0 = Block::text("tail-zero");
        let tail1 = Block::text("tail-one");
        let (t0_id, t1_id) = (tail0.id, tail1.id);
        c.append_loaded(vec![tail0, tail1]);
        c.check_invariants();
        let expected_undo_bytes: usize = c.undo.iter().map(HistoryEntry::bytes).sum();
        assert_eq!(c.undo_bytes, expected_undo_bytes);
        assert!(c.block(t0_id).is_some() && c.block(t1_id).is_some());

        let mut undos = 0;
        while c.undo() {
            undos += 1;
            c.check_invariants();
            assert!(c.block(t0_id).is_some() && c.block(t1_id).is_some());
        }
        assert!(undos >= 2);
        assert_eq!(c.doc.blocks.len(), 4);
        assert_eq!(c.block(b0_id).unwrap().text.text, "alpha");

        let mut redos = 0;
        while c.redo() {
            redos += 1;
            c.check_invariants();
            assert!(c.block(t0_id).is_some() && c.block(t1_id).is_some());
        }
        assert!(redos > undos);
        assert_eq!(c.doc.blocks.last().unwrap().id, t1_id);
    }

    #[test]
    fn multi_cursor_word_deletes_and_title_newline_sanitization() {
        let mut doc = Document::default();
        doc.title = RichText::plain("Title");
        doc.blocks = vec![Block::text("hello world"), Block::text("foo bar")];
        let (b0, b1) = (doc.blocks[0].id, doc.blocks[1].id);
        let mut c = Core::new(doc);

        c.sel = Selection::caret(Pos::new(b0, 0));
        c.add_cursor(Pos::new(b1, 0));
        c.delete_word_forward();
        assert_eq!(c.doc.blocks[0].text.text, " world");
        assert_eq!(c.doc.blocks[1].text.text, " bar");

        c.sel = Selection::caret(Pos::new(b0, c.doc.blocks[0].text.len()));
        c.add_cursor(Pos::new(b1, c.doc.blocks[1].text.len()));
        c.delete_word_back();
        assert_eq!(c.doc.blocks[0].text.text, " ");
        assert_eq!(c.doc.blocks[1].text.text, " ");

        c.sel = Selection::caret(Pos::new(TITLE, 5));
        c.add_cursor(Pos::new(b0, 1));
        c.insert_text("A\nB");
        assert!(!c.doc.title.text.contains('\n'), "TITLE must never receive newlines: {:?}", c.doc.title.text);
        assert_eq!(c.doc.title.text, "TitleAB");
    }

    #[test]
    fn multi_cursor_undo_coalescing_ime_grapheme_and_paste_title() {
        let mut doc = Document::default();
        doc.title = RichText::plain("Head");
        doc.blocks = vec![Block::text("foo bar"), Block::text("foo baz")];
        let (b0, b1) = (doc.blocks[0].id, doc.blocks[1].id);
        let mut c = Core::new(doc);

        c.sel = Selection::caret(Pos::new(b0, 3));
        c.add_cursor(Pos::new(b1, 3));
        for ch in ["O", "M", "E", "G", "A"] {
            c.insert_text(ch);
        }
        assert_eq!(c.doc.blocks[0].text.text, "fooOMEGA bar");
        assert_eq!(c.doc.blocks[1].text.text, "fooOMEGA baz");
        assert!(c.undo(), "consecutive multi-cursor typing coalesces into a single undo step");
        assert_eq!(c.doc.blocks[0].text.text, "foo bar");
        assert_eq!(c.doc.blocks[1].text.text, "foo baz");

        c.clear_extra_cursors();
        c.sel = Selection::caret(Pos::new(b0, 0));
        c.add_cursor(Pos::new(b1, 0));
        assert!(c.preview_composition(b0, 0..0, "ni", None));
        assert!(c.cancel_composition());
        assert_eq!(c.extra_sels.len(), 1, "canceling IME preedit must restore extra cursors");
        assert!(c.preview_composition(b0, 0..0, "ni", None));
        assert!(c.commit_composition("你"));
        assert_eq!(c.extra_sels.len(), 1, "committing IME preedit must keep extra cursors");
        assert_eq!(c.doc.blocks[0].text.text, "你foo bar");
        assert_eq!(c.doc.blocks[1].text.text, "你foo baz");

        let mut gdoc = Document::default();
        gdoc.blocks = vec![Block::text("e\u{0301} ok e\u{0301} done")];
        let gb = gdoc.blocks[0].id;
        let mut gc = Core::new(gdoc);
        gc.sel = Selection::caret(Pos::new(gb, 0));
        assert!(gc.select_next_occurrence());
        assert_eq!(gc.selected_text(), "e\u{0301}");
        assert!(gc.select_next_occurrence());
        assert_eq!(gc.extra_sels.len(), 1);

        c.sel = Selection::caret(Pos::new(TITLE, 4));
        c.add_cursor(Pos::new(b0, 0));
        c.multi_paste_text("X\nY");
        assert!(!c.doc.title.text.contains('\n'), "multi_paste_text must strip newlines in TITLE: {:?}", c.doc.title.text);
    }

    #[test]
    fn multi_cursor_structural_ops_and_horizontal_extend_preserve_invariants() {
        let mut c = doc(
            "<title>T</title><p>中文123</p><p>第二段abc</p><table><tbody><tr><td><p>cell1</p></td><td><p>cell2</p></td></tr></tbody></table><p>after</p>",
        );
        let p0 = c.doc.blocks[0].id;
        let p1 = c.doc.blocks[1].id;
        let tbl = c.doc.blocks[2].id;
        let p2 = c.doc.blocks[3].id;
        let cell0 = match &c.doc.blocks[2].kind {
            BlockKind::Table(t) => t.rows[0][0].blocks[0].id,
            _ => unreachable!(),
        };

        c.sel = Selection::caret(Pos::new(p1, c.len_of(p1)));
        c.move_right(true);
        c.check_invariants();
        assert_eq!(c.sel.anchor.block, p1);
        assert_eq!(c.sel.head.block, p1);

        c.sel = Selection::caret(Pos::new(cell0, 0));
        c.move_left(true);
        c.check_invariants();
        assert_eq!(c.sel.anchor.block, cell0);
        assert_eq!(c.sel.head.block, cell0);

        c.sel = Selection::caret(Pos::new(p0, 3));
        assert!(c.add_cursor(Pos::new(p1, 6)));
        assert_eq!(c.indent_all_paragraphs(), 3);
        c.check_invariants();
        assert_eq!(c.extra_sels.len(), 1);
        assert_eq!(c.space_document(), 2);
        c.check_invariants();

        c.caret_to_end_of(p1);
        c.check_invariants();
        assert!(!c.has_extra_cursors());

        c.sel = Selection::caret(Pos::new(p0, 0));
        assert!(c.add_cursor(Pos::new(p2, 0)));
        c.delete_block(p2);
        c.check_invariants();
        assert!(!c.has_extra_cursors());

        c.sel = Selection::caret(Pos::new(cell0, 0));
        assert!(c.add_cursor(Pos::new(p0, 0)));
        assert!(c.cell_step(true));
        c.check_invariants();
        assert!(!c.has_extra_cursors());

        c.sel = Selection::caret(Pos::new(p0, 0));
        assert!(c.add_cursor(Pos::new(p1, 0)));
        c.select_cells(crate::editor::table_ops::CellSel { table: tbl, anchor: (0, 0), head: (0, 1), kind: crate::editor::table_ops::CellSelKind::Range });
        c.check_invariants();
        assert!(!c.has_extra_cursors());
        c.cell_sel = None;

        let img = crate::docxml::parse("<title></title><img src=\"a.png\"/>").unwrap().blocks;
        let img_id = img[0].id;
        c.sel = Selection::caret(Pos::new(p0, 0));
        assert!(c.add_cursor(Pos::new(p1, 0)));
        c.replace_empty_or_insert_at(img, p0, DropPlace::After);
        c.sel = Selection::caret(Pos::new(img_id, 0));
        c.check_invariants();
        assert!(!c.has_extra_cursors());

        let mut vim = super::super::vim::VimState::default();
        vim.mode = super::super::vim::VimMode::VisualChar;
        c.sel = Selection { anchor: Pos::new(p0, 0), head: Pos::new(p0, 3) };
        assert!(c.add_cursor(Pos::new(p1, 0)));
        vim.handle_key(&mut c, super::super::vim::VimKey::char('j'));
        c.check_invariants();
        assert!(!c.has_extra_cursors());

        let fold_doc = crate::docxml::parse("<title>F</title><h1>Section</h1><p>inside</p>").unwrap();
        let mut fc = Core::new(fold_doc);
        let h1 = fc.doc.blocks[0].id;
        let inner = fc.doc.blocks[1].id;
        fc.sel = Selection::caret(Pos::new(h1, 0));
        assert!(fc.add_cursor(Pos::new(inner, 0)));
        fc.doc.blocks[0].folded = true;
        fc.invalidate_units();
        fc.unhide_selection();
        fc.check_invariants();
        assert!(!fc.has_extra_cursors());

        fc.doc.blocks[0].folded = false;
        fc.invalidate_units();
        assert!(fc.add_cursor(Pos::new(inner, 0)));
        fc.set_single_sel(Selection::caret(Pos::new(h1, 1)));
        fc.check_invariants();
        assert!(!fc.has_extra_cursors());
        assert_eq!(fc.sel, Selection::caret(Pos::new(h1, 1)));
    }
}
