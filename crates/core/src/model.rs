use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);

impl BlockId {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        BlockId(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

pub const UNTITLED: &str = "未命名文档";
static UNTITLED_NAME: std::sync::RwLock<&'static str> = std::sync::RwLock::new(UNTITLED);

pub fn untitled() -> &'static str { *UNTITLED_NAME.read().unwrap_or_else(|e| e.into_inner()) }
pub fn set_untitled(name: &'static str) { *UNTITLED_NAME.write().unwrap_or_else(|e| e.into_inner()) = name; }

pub fn display_title(t: &str) -> String {
    let t = t.trim();
    if t.is_empty() { untitled().to_string() } else { t.to_string() }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ColorName(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationKind {
    Wavy,
    Circle,
    Highlight,
    Underline,
    Line,
    Dotted,
    Double,
    Strike,
    Cross,
    Arrow,
    Bracket,
    Box,
}

impl AnnotationKind {
    pub const ALL: [Self; 12] = [
        Self::Wavy,
        Self::Circle,
        Self::Highlight,
        Self::Underline,
        Self::Line,
        Self::Dotted,
        Self::Double,
        Self::Strike,
        Self::Cross,
        Self::Arrow,
        Self::Bracket,
        Self::Box,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wavy => "wavy",
            Self::Circle => "circle",
            Self::Highlight => "highlight",
            Self::Underline => "underline",
            Self::Line => "line",
            Self::Dotted => "dotted",
            Self::Double => "double",
            Self::Strike => "strike",
            Self::Cross => "cross",
            Self::Arrow => "arrow",
            Self::Bracket => "bracket",
            Self::Box => "box",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "wavy" => Some(Self::Wavy),
            "circle" => Some(Self::Circle),
            "highlight" => Some(Self::Highlight),
            "underline" => Some(Self::Underline),
            "line" => Some(Self::Line),
            "dotted" => Some(Self::Dotted),
            "double" => Some(Self::Double),
            "strike" => Some(Self::Strike),
            "cross" => Some(Self::Cross),
            "arrow" => Some(Self::Arrow),
            "bracket" => Some(Self::Bracket),
            "box" => Some(Self::Box),
            _ => None,
        }
    }

    pub fn default_color(self) -> &'static str {
        match self {
            Self::Wavy | Self::Underline => "purple",
            Self::Circle | Self::Arrow => "blue",
            Self::Highlight => "yellow",
            Self::Line | Self::Dotted | Self::Bracket => "gray",
            Self::Double => "green",
            Self::Strike | Self::Cross => "red",
            Self::Box => "orange",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Annotation {
    pub kind: AnnotationKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl Annotation {
    pub fn new(kind: AnnotationKind, color: Option<String>) -> Self {
        Self { kind, color: color.filter(|c| !c.is_empty()) }
    }

    pub fn resolved_color(&self) -> &str {
        self.color.as_deref().unwrap_or_else(|| self.kind.default_color())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    pub text_color: Option<ColorName>,
    pub bg_color: Option<ColorName>,
    pub annotation: Option<Annotation>,
    pub inline: Option<Inline>,
    pub comments: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Inline {
    pub kind: InlineKind,
    pub xml: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InlineKind {
    Equation(String),
    File(FileBlock),
    Button(InlineButton),
    Reminder(InlineReminder),
    DocLink(InlineDocLink),
    Footnote(String),
    Other { tag: String },
}

impl PartialEq for Inline {
    fn eq(&self, other: &Self) -> bool {
        self.xml == other.xml
    }
}

impl Eq for Inline {}

impl std::hash::Hash for Inline {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.xml.hash(h)
    }
}

impl Inline {
    pub fn equation(&self) -> Option<&str> {
        match &self.kind {
            InlineKind::Equation(src) => Some(src),
            _ => None,
        }
    }

    pub fn file(&self) -> Option<&FileBlock> {
        match &self.kind {
            InlineKind::File(f) => Some(f),
            _ => None,
        }
    }

    pub fn button(&self) -> Option<&InlineButton> {
        match &self.kind {
            InlineKind::Button(b) => Some(b),
            _ => None,
        }
    }

    pub fn reminder(&self) -> Option<&InlineReminder> {
        match &self.kind {
            InlineKind::Reminder(r) => Some(r),
            _ => None,
        }
    }

    pub fn doc_link(&self) -> Option<&InlineDocLink> {
        match &self.kind {
            InlineKind::DocLink(l) => Some(l),
            _ => None,
        }
    }

    pub fn footnote(&self) -> Option<&str> {
        match &self.kind {
            InlineKind::Footnote(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InlineButton {
    pub text: String,
    pub action: ButtonAction,
    pub src: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    OpenLink,
    DuplicatePage,
    FollowPage,
}

impl ButtonAction {
    pub fn name(self) -> &'static str {
        match self {
            ButtonAction::OpenLink => "OpenLink",
            ButtonAction::DuplicatePage => "DuplicatePage",
            ButtonAction::FollowPage => "FollowPage",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ButtonAction::OpenLink => "打开超链接",
            ButtonAction::DuplicatePage => "创建副本",
            ButtonAction::FollowPage => "关注文档更新",
        }
    }
}

pub const BUTTON_DEFAULT_COLOR: &str = "light-blue";

impl InlineButton {
    pub fn new(action: ButtonAction) -> Self {
        InlineButton { text: action.label().into(), action, src: String::new(), color: BUTTON_DEFAULT_COLOR.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineReminder {
    pub expire: i64,
    pub notify: i64,
    pub should_notify: bool,
    pub whole_day: bool,
}

impl InlineReminder {
    pub const COUNTDOWN_EXPIRE: i64 = i64::MIN;

    pub fn is_countdown(&self) -> bool {
        self.expire == Self::COUNTDOWN_EXPIRE
    }

    pub fn label(&self, sep: &str) -> String {
        let (y, m, d, h, mi) = crate::time::civil(self.expire.max(0) as u64 / 1000);
        if self.whole_day { format!("{y}年{m}月{d}日") } else { format!("{y}年{m}月{d}日{sep}{h:02}:{mi:02}") }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineDocLink {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub len: usize,
    pub marks: Marks,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichText {
    pub text: String,
    pub runs: Vec<Run>,
}

impl RichText {
    pub fn plain_text(&self) -> String {
        if !self.text.contains('\u{fffc}') {
            return self.text.clone();
        }
        let mut out = String::with_capacity(self.text.len());
        for (r, m) in self.spans() {
            match m.inline.as_ref().and_then(Inline::equation) {
                Some(src) => {
                    for _ in self.text[r].chars() {
                        out.push_str(src);
                    }
                }
                None => out.push_str(&self.text[r].replace('\u{fffc}', "")),
            }
        }
        out
    }

    pub fn plain(s: impl Into<String>) -> Self {
        let text: String = s.into();
        let runs = if text.is_empty() {
            vec![]
        } else {
            vec![Run { len: text.len(), marks: Marks::default() }]
        };
        RichText { text, runs }
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn push(&mut self, s: &str, marks: Marks) {
        if s.is_empty() {
            return;
        }
        self.text.push_str(s);
        match self.runs.last_mut() {
            Some(last) if last.marks == marks => last.len += s.len(),
            _ => self.runs.push(Run { len: s.len(), marks }),
        }
    }

    pub fn append(&mut self, other: &RichText) {
        let mut off = 0;
        for run in &other.runs {
            self.push(&other.text[off..off + run.len], run.marks.clone());
            off += run.len;
        }
    }

    pub fn spans(&self) -> impl Iterator<Item = (Range<usize>, &Marks)> {
        let mut off = 0;
        self.runs.iter().map(move |r| {
            let range = off..off + r.len;
            off += r.len;
            (range, &r.marks)
        })
    }

    pub fn marks_at(&self, offset: usize) -> Marks {
        let mut last = Marks::default();
        let mut off = 0;
        for (i, run) in self.runs.iter().enumerate() {
            let range = off..off + run.len;
            off = range.end;
            let marks = &run.marks;
            if range.start < offset && offset < range.end {
                return Marks { inline: None, ..marks.clone() };
            }
            if range.start < offset && offset == range.end {
                let mut out = typing_marks(marks);
                if let Some(next) = self.runs.get(i + 1).map(|r| &r.marks) {
                    if marks.annotation.is_some() && next.annotation == marks.annotation {
                        out.annotation = marks.annotation.clone();
                    }
                    if !marks.comments.is_empty() && !next.comments.is_empty() {
                        out.comments = marks.comments.iter().filter(|id| next.comments.contains(id)).cloned().collect();
                    }
                }
                return out;
            }
            if range.start >= offset {
                if offset == 0 {
                    return typing_marks(marks);
                }
                break;
            }
            last = marks.clone();
        }
        typing_marks(&last)
    }

    fn clamp(&self, range: Range<usize>) -> Range<usize> {
        debug_assert!(self.text.is_char_boundary(range.start.min(self.len())) && self.text.is_char_boundary(range.end.min(self.len())), "{range:?} in {:?}", self.text);
        let e = self.text.floor_char_boundary(range.end);
        self.text.floor_char_boundary(range.start).min(e)..e
    }

    pub fn slice(&self, range: Range<usize>) -> RichText {
        let range = self.clamp(range);
        let mut out = RichText::default();
        for (r, marks) in self.spans() {
            let s = r.start.max(range.start);
            let e = r.end.min(range.end);
            if s < e {
                out.push(&self.text[s..e], marks.clone());
            }
        }
        out
    }

    pub fn replace(&mut self, range: Range<usize>, insert: &RichText) {
        let mut out = self.slice(0..range.start);
        out.append(insert);
        out.append(&self.slice(range.end..self.len()));
        *self = out;
    }

    pub fn insert_plain(&mut self, offset: usize, s: &str, marks: Marks) {
        if s.is_empty() {
            return;
        }
        let old_len = self.text.len();
        let offset = self.text.floor_char_boundary(offset.min(old_len));
        self.text.insert_str(offset, s);
        let slen = s.len();
        if self.runs.is_empty() {
            self.runs.push(Run { len: slen, marks });
            return;
        }
        if offset == old_len {
            if let Some(last) = self.runs.last_mut() && last.marks == marks {
                last.len += slen;
            } else {
                self.runs.push(Run { len: slen, marks });
            }
            return;
        }
        if offset == 0 {
            if self.runs[0].marks == marks {
                self.runs[0].len += slen;
            } else {
                self.runs.insert(0, Run { len: slen, marks });
            }
            return;
        }
        let mut off = 0;
        for i in 0..self.runs.len() {
            let end = off + self.runs[i].len;
            if offset <= end {
                if self.runs[i].marks == marks {
                    self.runs[i].len += slen;
                } else if offset == end {
                    if self.runs.get(i + 1).is_some_and(|n| n.marks == marks) {
                        self.runs[i + 1].len += slen;
                    } else {
                        self.runs.insert(i + 1, Run { len: slen, marks });
                    }
                } else {
                    let left = offset - off;
                    let right = end - offset;
                    let right_marks = self.runs[i].marks.clone();
                    self.runs[i].len = left;
                    self.runs.splice(i + 1..i + 1, [Run { len: slen, marks }, Run { len: right, marks: right_marks }]);
                }
                return;
            }
            off = end;
        }
    }

    pub fn delete_range(&mut self, range: Range<usize>) {
        let range = self.clamp(range);
        if range.is_empty() {
            return;
        }
        self.text.drain(range.clone());
        let mut off = 0;
        let mut any_zero = false;
        for r in &mut self.runs {
            let end = off + r.len;
            let a = off.max(range.start);
            let b = end.min(range.end);
            if a < b {
                r.len -= b - a;
                if r.len == 0 {
                    any_zero = true;
                }
            }
            off = end;
            if off >= range.end {
                break;
            }
        }
        if any_zero {
            let mut w = 0;
            for i in 0..self.runs.len() {
                if self.runs[i].len == 0 {
                    continue;
                }
                if w > 0 && self.runs[w - 1].marks == self.runs[i].marks {
                    self.runs[w - 1].len += self.runs[i].len;
                } else {
                    if w != i {
                        self.runs.swap(w, i);
                    }
                    w += 1;
                }
            }
            self.runs.truncate(w);
        }
    }

    pub fn replace_plain(&mut self, range: Range<usize>, s: &str, marks: Marks) {
        let range = self.clamp(range);
        if range.is_empty() {
            self.insert_plain(range.start, s, marks);
            return;
        }
        if s.is_empty() {
            self.delete_range(range);
            return;
        }
        if self.runs.len() == 1 && self.runs[0].marks == marks {
            self.text.replace_range(range, s);
            self.runs[0].len = self.text.len();
            return;
        }
        let at = range.start;
        self.delete_range(range);
        self.insert_plain(at, s, marks);
    }

    pub fn split_off(&mut self, offset: usize) -> RichText {
        let tail = self.slice(offset..self.len());
        *self = self.slice(0..offset);
        tail
    }

    pub fn update_marks(&mut self, range: Range<usize>, f: impl Fn(&mut Marks)) {
        let range = self.clamp(range);
        if range.is_empty() {
            return;
        }
        let mut out = RichText::default();
        for (r, marks) in self.spans() {
            let a = r.start;
            let b = r.end;
            let s = a.max(range.start).min(b);
            let e = b.min(range.end).max(s);
            out.push(&self.text[a..s], marks.clone());
            let mut m = marks.clone();
            f(&mut m);
            out.push(&self.text[s..e], m);
            out.push(&self.text[e..b], marks.clone());
        }
        *self = out;
    }

    pub fn all_marks(&self, range: Range<usize>, f: impl Fn(&Marks) -> bool) -> bool {
        if range.is_empty() {
            return f(&self.marks_at(range.start));
        }
        self.spans()
            .filter(|(r, _)| r.start < range.end && r.end > range.start)
            .all(|(_, m)| f(m))
    }
}

fn typing_marks(m: &Marks) -> Marks {
    Marks {
        link: None,
        code: false,
        annotation: None,
        inline: None,
        comments: vec![],
        ..m.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub blocks: Vec<Block>,
    pub bg: Option<ColorName>,
    pub valign: Option<String>,
    pub colspan: u32,
    pub rowspan: u32,
}

impl TableCell {
    pub fn empty() -> Self {
        TableCell {
            blocks: vec![Block::text("")],
            bg: None,
            valign: None,
            colspan: 1,
            rowspan: 1,
        }
    }

    pub fn covered() -> Self {
        TableCell { blocks: vec![], bg: None, valign: None, colspan: 0, rowspan: 0 }
    }

    pub fn is_covered(&self) -> bool {
        self.colspan == 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub col_widths: Vec<f32>,
    pub header_rows: usize,
    pub header_col: bool,
    pub caption: Option<String>,
    pub rows: Vec<Vec<TableCell>>,
    pub nowrap: Vec<bool>,
}

impl Table {
    pub const DEFAULT_WIDTH: f32 = 100.;
    pub const MIN_WIDTH: f32 = 50.;

    pub fn ncols(&self) -> usize {
        self.col_widths.len()
    }

    pub fn nowrap(&self, c: usize) -> bool {
        self.nowrap.get(c) == Some(&true)
    }

    pub fn set_nowrap(&mut self, cols: impl IntoIterator<Item = usize>, nowrap: bool) {
        self.nowrap.resize(self.ncols(), false);
        for c in cols { if let Some(x) = self.nowrap.get_mut(c) { *x = nowrap; } }
        self.tidy_nowrap();
    }

    fn tidy_nowrap(&mut self) {
        if self.nowrap.contains(&true) { self.nowrap.resize(self.ncols(), false) } else { self.nowrap.clear() }
    }

    pub fn fits(&self) -> bool {
        !self.col_widths.is_empty() && self.col_widths.iter().all(|w| *w == Self::DEFAULT_WIDTH)
    }

    pub fn widths_in(&self, avail: f32) -> Vec<f32> {
        let n = self.col_widths.len();
        if !self.fits() || avail.floor() <= n as f32 * Self::DEFAULT_WIDTH {
            return self.col_widths.clone();
        }
        let each = (avail / n as f32).floor();
        let mut w = vec![each; n];
        w[n - 1] = avail.floor() - each * (n - 1) as f32;
        w
    }

    pub fn origin(&self, r: usize, c: usize) -> (usize, usize) {
        for or in (0..=r).rev() {
            for oc in (0..=c).rev() {
                let cell = &self.rows[or][oc];
                if !cell.is_covered() && or + cell.rowspan as usize > r && oc + cell.colspan as usize > c {
                    return (or, oc);
                }
            }
        }
        (r, c)
    }

    pub fn cells(&self) -> impl Iterator<Item = (usize, usize, &TableCell)> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(r, row)| row.iter().enumerate().map(move |(c, cell)| (r, c, cell)))
            .filter(|(_, _, cell)| !cell.is_covered())
    }

    pub fn repair(&mut self) {
        let n = self.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(self.col_widths.len()).max(1);
        self.col_widths.resize(n, Self::DEFAULT_WIDTH);
        if self.rows.is_empty() {
            self.rows.push(vec![]);
        }
        for row in &mut self.rows {
            row.resize_with(n, TableCell::empty);
        }
        let nrows = self.rows.len();
        let mut owned = vec![vec![false; n]; nrows];
        for r in 0..nrows {
            for c in 0..n {
                if owned[r][c] {
                    if !self.rows[r][c].is_covered() {
                        self.rows[r][c] = TableCell::covered();
                    }
                    continue;
                }
                let cell = &mut self.rows[r][c];
                if cell.is_covered() {
                    *cell = TableCell::empty();
                }
                let mut cs = (cell.colspan.max(1) as usize).min(n - c);
                if let Some(k) = (1..cs).find(|k| owned[r][c + k]) {
                    cs = k;
                }
                let rs = (cell.rowspan.max(1) as usize).min(nrows - r);
                let rs = (1..rs).find(|k| (c..c + cs).any(|x| owned[r + k][x])).unwrap_or(rs);
                cell.colspan = cs as u32;
                cell.rowspan = rs as u32;
                for row in owned.iter_mut().skip(r).take(rs) {
                    row[c..c + cs].iter_mut().for_each(|o| *o = true);
                }
            }
        }
        self.header_rows = self.header_rows.min(nrows);
        self.tidy_nowrap();
    }

    fn take_cells(&mut self) -> Vec<(usize, usize, usize, usize, TableCell)> {
        let mut out = vec![];
        for (r, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
            for (c, cell) in row.into_iter().enumerate() {
                if !cell.is_covered() {
                    out.push((r, c, cell.rowspan as usize, cell.colspan as usize, cell));
                }
            }
        }
        out
    }

    fn put_cells(&mut self, nrows: usize, cells: Vec<(usize, usize, usize, usize, TableCell)>) {
        let n = self.col_widths.len();
        let mut rows: Vec<Vec<Option<TableCell>>> = (0..nrows).map(|_| (0..n).map(|_| None).collect()).collect();
        for (r, c, rs, cs, mut cell) in cells {
            if rs == 0 || cs == 0 || r >= nrows || c >= n {
                continue;
            }
            cell.rowspan = rs as u32;
            cell.colspan = cs as u32;
            for row in rows.iter_mut().skip(r).take(rs) {
                for slot in row.iter_mut().skip(c).take(cs) {
                    *slot = Some(TableCell::covered());
                }
            }
            rows[r][c] = Some(cell);
        }
        self.rows = rows.into_iter().map(|row| row.into_iter().map(|c| c.unwrap_or_else(TableCell::empty)).collect()).collect();
        self.repair();
    }

    pub fn insert_row(&mut self, at: usize) {
        let nrows = self.rows.len() + 1;
        let cells = self.take_cells().into_iter().map(|(r, c, rs, cs, cell)| {
            let (top, end) = (r + (r >= at) as usize, r + rs + (r + rs > at) as usize);
            (top, c, end - top, cs, cell)
        });
        let cells = cells.collect();
        self.put_cells(nrows, cells);
    }

    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.col_widths.len());
        let nrows = self.rows.len();
        let cells = self.take_cells().into_iter().map(|(r, c, rs, cs, cell)| {
            let (left, end) = (c + (c >= at) as usize, c + cs + (c + cs > at) as usize);
            (r, left, rs, end - left, cell)
        });
        let cells = cells.collect();
        self.col_widths.insert(at, Self::DEFAULT_WIDTH);
        if !self.nowrap.is_empty() { self.nowrap.insert(at.min(self.nowrap.len()), false); }
        self.put_cells(nrows, cells);
    }

    pub fn delete_rows(&mut self, range: std::ops::Range<usize>) {
        let (a, b) = (range.start, range.end.min(self.rows.len()));
        if a >= b {
            return;
        }
        let f = |x: usize| if x <= a { x } else if x >= b { x - (b - a) } else { a };
        let nrows = self.rows.len() - (b - a);
        let cells = self.take_cells().into_iter().map(|(r, c, rs, cs, cell)| {
            let (top, end) = (f(r), f(r + rs));
            (top, c, end.saturating_sub(top), cs, cell)
        });
        let cells = cells.collect();
        self.put_cells(nrows, cells);
    }

    pub fn delete_cols(&mut self, range: std::ops::Range<usize>) {
        let (a, b) = (range.start, range.end.min(self.col_widths.len()));
        if a >= b {
            return;
        }
        let f = |x: usize| if x <= a { x } else if x >= b { x - (b - a) } else { a };
        let nrows = self.rows.len();
        let cells = self.take_cells().into_iter().map(|(r, c, rs, cs, cell)| {
            let (left, end) = (f(c), f(c + cs));
            (r, left, rs, end.saturating_sub(left), cell)
        });
        let cells = cells.collect();
        self.col_widths.drain(a..b);
        if !self.nowrap.is_empty() { self.nowrap.drain(a.min(self.nowrap.len())..b.min(self.nowrap.len())); }
        self.put_cells(nrows, cells);
    }

    pub fn move_rows(&mut self, range: std::ops::Range<usize>, to: usize) {
        let order = reordered(self.rows.len(), range, to);
        self.rows = permute(std::mem::take(&mut self.rows), &order);
        self.repair();
    }

    pub fn move_cols(&mut self, range: std::ops::Range<usize>, to: usize) {
        let order = reordered(self.col_widths.len(), range, to);
        self.col_widths = order.iter().map(|&i| self.col_widths[i]).collect();
        if !self.nowrap.is_empty() { self.nowrap.resize(order.len(), false); self.nowrap = order.iter().map(|&i| self.nowrap[i]).collect(); }
        for row in &mut self.rows {
            *row = permute(std::mem::take(row), &order);
        }
        self.repair();
    }

    pub fn expand(&self, mut r: CellRange) -> CellRange {
        loop {
            let mut grown = r;
            for row in r.top..=r.bottom {
                for col in r.left..=r.right {
                    let (or, oc) = self.origin(row, col);
                    let cell = &self.rows[or][oc];
                    grown.top = grown.top.min(or);
                    grown.left = grown.left.min(oc);
                    grown.bottom = grown.bottom.max(or + cell.rowspan.max(1) as usize - 1);
                    grown.right = grown.right.max(oc + cell.colspan.max(1) as usize - 1);
                }
            }
            if grown == r {
                return r;
            }
            r = grown;
        }
    }

    pub fn cells_in(&self, r: CellRange) -> Vec<(usize, usize)> {
        self.cells().filter(|(row, col, _)| r.contains(*row, *col)).map(|(row, col, _)| (row, col)).collect()
    }

    pub fn merge(&mut self, r: CellRange) {
        let r = self.expand(r);
        let cells = self.cells_in(r);
        if cells.len() < 2 {
            return;
        }
        let mut blocks = vec![];
        for &(row, col) in &cells {
            let cell = std::mem::replace(&mut self.rows[row][col], TableCell::covered());
            let empty = cell.blocks.iter().all(|b| b.text.is_empty() && b.children.is_empty() && b.kind.has_text());
            if !empty {
                blocks.extend(cell.blocks);
            }
            if (row, col) == (r.top, r.left) {
                self.rows[row][col] = TableCell { blocks: vec![], ..cell };
            }
        }
        let origin = &mut self.rows[r.top][r.left];
        if blocks.is_empty() {
            blocks.push(Block::text(""));
        }
        origin.blocks = blocks;
        origin.rowspan = (r.bottom - r.top + 1) as u32;
        origin.colspan = (r.right - r.left + 1) as u32;
    }

    pub fn unmerge(&mut self, r: usize, c: usize) {
        let cell = &mut self.rows[r][c];
        let (rs, cs) = (cell.rowspan as usize, cell.colspan as usize);
        cell.rowspan = 1;
        cell.colspan = 1;
        for row in self.rows.iter_mut().skip(r).take(rs) {
            for slot in row.iter_mut().skip(c).take(cs) {
                if slot.is_covered() {
                    *slot = TableCell::empty();
                }
            }
        }
    }

}

fn reordered(n: usize, range: std::ops::Range<usize>, to: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).filter(|i| !range.contains(i)).collect();
    let at = order.iter().filter(|&&i| i < to).count();
    order.splice(at..at, range);
    order
}

fn permute<T>(v: Vec<T>, order: &[usize]) -> Vec<T> {
    let mut old: Vec<Option<T>> = v.into_iter().map(Some).collect();
    order.iter().filter_map(|&i| old.get_mut(i)?.take()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}

impl CellRange {
    pub fn span(a: (usize, usize), b: (usize, usize)) -> Self {
        CellRange { top: a.0.min(b.0), left: a.1.min(b.1), bottom: a.0.max(b.0), right: a.1.max(b.1) }
    }

    pub fn contains(&self, r: usize, c: usize) -> bool {
        (self.top..=self.bottom).contains(&r) && (self.left..=self.right).contains(&c)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Text,
    Heading { level: u8, seq_auto: bool },
    Bullet,
    Ordered { seq: Option<u32> },
    Todo { done: bool },
    Code { lang: String, caption: Option<String>, wrap: bool, show_code: bool, raw: bool, lines: bool },
    Quote,
    Callout {
        emoji: String,
        bg: Option<ColorName>,
        border: Option<ColorName>,
        text_color: Option<ColorName>,
        md: Option<String>,
    },
    Divider,
    Image {
        src_kind: String,
        src: String,
        width: Option<f32>,
        height: Option<f32>,
        caption: Option<String>,
        crop: Option<[f32; 4]>,
        share: Option<f32>,
    },
    Table(Table),
    Grid,
    Column { ratio: f32 },
    SubPageList,
    Countdown(Countdown),
    File(FileBlock),
    Board(std::sync::Arc<crate::whiteboard::Board>),
    DataTable(crate::table::TableRef),
    Raw { tag: String, xml: String },
}

static CODE_WRAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_CODE_LANG: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
static LAST_CODE_WRAP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

thread_local! {
    static CODE_DEFAULTS_LOCAL: std::cell::Cell<bool> = const { std::cell::Cell::new(cfg!(test)) };
    static CODE_WRAP_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_CODE_LANG_HERE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static LAST_CODE_WRAP_HERE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub struct CodeDefaultsGuard {
    prev_local: bool,
    prev_wrap: bool,
    prev_lang: String,
    prev_last_wrap: u8,
}

impl CodeDefaultsGuard {
    pub fn isolate() -> Self {
        let prev_local = CODE_DEFAULTS_LOCAL.with(|c| c.replace(true));
        let prev_wrap = CODE_WRAP_HERE.with(|c| c.replace(false));
        let prev_lang = LAST_CODE_LANG_HERE.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let prev_last_wrap = LAST_CODE_WRAP_HERE.with(|c| c.replace(0));
        Self { prev_local, prev_wrap, prev_lang, prev_last_wrap }
    }
}

impl Drop for CodeDefaultsGuard {
    fn drop(&mut self) {
        CODE_WRAP_HERE.with(|c| c.set(self.prev_wrap));
        LAST_CODE_LANG_HERE.with(|c| *c.borrow_mut() = std::mem::take(&mut self.prev_lang));
        LAST_CODE_WRAP_HERE.with(|c| c.set(self.prev_last_wrap));
        CODE_DEFAULTS_LOCAL.with(|c| c.set(self.prev_local));
    }
}

fn code_defaults_local() -> bool {
    CODE_DEFAULTS_LOCAL.with(|c| c.get())
}

pub fn set_code_wrap(on: bool) {
    if code_defaults_local() {
        CODE_WRAP_HERE.with(|c| c.set(on));
    } else {
        CODE_WRAP.store(on, Ordering::Relaxed);
    }
}

pub fn code_wrap() -> bool {
    if code_defaults_local() { CODE_WRAP_HERE.with(|c| c.get()) } else { CODE_WRAP.load(Ordering::Relaxed) }
}

pub fn set_last_code_lang(lang: &str) {
    let val = lang.trim();
    let val = if val.is_empty() { String::new() } else { crate::lang::exact(val).unwrap_or(val).to_string() };
    if code_defaults_local() {
        LAST_CODE_LANG_HERE.with(|c| *c.borrow_mut() = val);
    } else {
        *LAST_CODE_LANG.write().unwrap_or_else(|e| e.into_inner()) = val;
    }
}

pub fn last_code_lang() -> String {
    if code_defaults_local() {
        LAST_CODE_LANG_HERE.with(|c| {
            let s = c.borrow();
            if s.trim().is_empty() { crate::lang::PLAIN.into() } else { s.clone() }
        })
    } else {
        let s = LAST_CODE_LANG.read().unwrap_or_else(|e| e.into_inner()).clone();
        if s.trim().is_empty() { crate::lang::PLAIN.into() } else { s }
    }
}

pub fn set_last_code_wrap(on: Option<bool>) {
    let v = match on { None => 0, Some(false) => 1, Some(true) => 2 };
    if code_defaults_local() {
        LAST_CODE_WRAP_HERE.with(|c| c.set(v));
    } else {
        LAST_CODE_WRAP.store(v, Ordering::Relaxed);
    }
}

pub fn last_code_wrap() -> Option<bool> {
    let v = if code_defaults_local() { LAST_CODE_WRAP_HERE.with(|c| c.get()) } else { LAST_CODE_WRAP.load(Ordering::Relaxed) };
    match v { 1 => Some(false), 2 => Some(true), _ => None }
}

pub fn new_code_wrap() -> bool {
    last_code_wrap().unwrap_or_else(code_wrap)
}

impl BlockKind {
    pub fn code(lang: impl Into<String>) -> BlockKind {
        BlockKind::Code { lang: lang.into(), caption: None, wrap: code_wrap(), show_code: false, raw: false, lines: true }
    }

    pub fn new_code(lang: Option<&str>) -> BlockKind {
        let lang = lang
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(last_code_lang, |s| crate::lang::exact(s).unwrap_or(s).to_string());
        BlockKind::Code { lang, caption: None, wrap: new_code_wrap(), show_code: false, raw: false, lines: true }
    }

    pub fn has_text(&self) -> bool {
        matches!(
            self,
            BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
                | BlockKind::Code { .. }
        )
    }

    pub fn is_container(&self) -> bool {
        matches!(
            self,
            BlockKind::Quote | BlockKind::Callout { .. } | BlockKind::Grid | BlockKind::Column { .. }
        )
    }

    pub fn nests(&self) -> bool {
        matches!(self, BlockKind::Text | BlockKind::Heading { .. } | BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. })
    }

    pub fn is_list(&self) -> bool {
        matches!(self, BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. })
    }

    pub fn takes_bg(&self) -> bool {
        matches!(
            self,
            BlockKind::Text | BlockKind::Heading { .. } | BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } | BlockKind::Quote
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Countdown {
    pub duration: f64,
    pub start: u64,
    pub notify: bool,
    pub color: String,
    pub by_date: bool,
    pub dhms: [u32; 4],
    pub date: String,
    pub time: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileBlock {
    pub src_kind: String,
    pub src: String,
    pub name: String,
    pub view: FileView,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileView {
    Card,
    Preview,
}

pub const EMBED_MIN_HEIGHT: f32 = 160.;
pub const EMBED_MAX_HEIGHT: f32 = 800.;
pub const EMBED_DEFAULT_HEIGHT: f32 = 360.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum EmbedView {
    #[default]
    Card,
    Preview,
}

impl EmbedView {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Card => "Card",
            Self::Preview => "Preview",
        }
    }

    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("preview") {
            Self::Preview
        } else {
            Self::Card
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EmbedBlock {
    pub target: String,
    pub view: EmbedView,
    pub height: Option<f32>,
    pub title: Option<String>,
    pub raw_wiki: Option<String>,
}

impl EmbedBlock {
    pub fn new(target: impl Into<String>, view: EmbedView) -> Self {
        Self {
            target: target.into(),
            view,
            height: None,
            title: None,
            raw_wiki: None,
        }
    }

    pub fn with_height(mut self, height: f32) -> Self {
        if height.is_finite() {
            self.height = Some(height.clamp(EMBED_MIN_HEIGHT, EMBED_MAX_HEIGHT));
        }
        self
    }

    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        let t = title.into();
        self.title = (!t.trim().is_empty()).then_some(t);
        self
    }

    pub fn with_raw_wiki(mut self, raw_wiki: impl Into<String>) -> Self {
        let w = raw_wiki.into();
        self.raw_wiki = (!w.trim().is_empty()).then_some(w);
        self
    }

    pub fn clamped_height(&self) -> f32 {
        self.height
            .filter(|h| h.is_finite())
            .unwrap_or(EMBED_DEFAULT_HEIGHT)
            .clamp(EMBED_MIN_HEIGHT, EMBED_MAX_HEIGHT)
    }

    pub fn display_title(&self) -> String {
        if let Some(t) = self.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            return t.to_string();
        }
        if let Some(raw) = self.raw_wiki.as_deref()
            && let Some(inner) = raw.trim().strip_prefix("![[").and_then(|s| s.strip_suffix("]]"))
        {
            if let Some((_, alias)) = inner.split_once('|') {
                let alias = alias.trim();
                if !alias.is_empty() {
                    return alias.to_string();
                }
            }
            let base = inner.split('|').next().unwrap_or(inner).split('#').next().unwrap_or(inner).trim();
            if let Some(stem) = std::path::Path::new(base).file_stem().and_then(|s| s.to_str())
                && !stem.is_empty()
            {
                return stem.to_string();
            }
        }
        std::path::Path::new(&self.target)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| display_title(&self.target))
    }

    pub fn to_docxml(&self) -> String {
        crate::docxml::serialize_embed_xml(self)
    }

    pub fn from_docxml(xml: &str) -> Option<Self> {
        crate::docxml::parse_embed_xml(xml)
    }

    pub fn to_markdown(&self) -> String {
        if let Some(raw) = self.raw_wiki.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if raw.starts_with("![[") && raw.ends_with("]]") {
                return raw.to_string();
            }
            return format!("![[{raw}]]");
        }
        format!("![[{}]]", self.target.trim())
    }
}

pub const MIN_IMAGE_ROW_COLS: usize = 2;
pub const MAX_IMAGE_ROW_COLS: usize = 5;
pub const MIN_IMAGE_ROW_RATIO: f32 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub struct ImageItem {
    pub src_kind: String,
    pub src: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub caption: Option<String>,
    pub crop: Option<[f32; 4]>,
    pub share: Option<f32>,
    pub align: Align,
}

impl ImageItem {
    pub fn new(src: impl Into<String>) -> Self {
        Self {
            src_kind: "src".into(),
            src: src.into(),
            width: None,
            height: None,
            caption: None,
            crop: None,
            share: None,
            align: Align::Center,
        }
    }

    pub fn from_block(b: &Block) -> Option<Self> {
        let BlockKind::Image { src_kind, src, width, height, caption, crop, share } = &b.kind else {
            return None;
        };
        Some(Self {
            src_kind: src_kind.clone(),
            src: src.clone(),
            width: *width,
            height: *height,
            caption: caption.clone(),
            crop: *crop,
            share: *share,
            align: b.align,
        })
    }

    pub fn into_block(self) -> Block {
        let mut b = Block::new(
            BlockKind::Image {
                src_kind: self.src_kind,
                src: self.src,
                width: self.width,
                height: self.height,
                caption: self.caption,
                crop: self.crop,
                share: self.share,
            },
            RichText::default(),
        );
        b.align = self.align;
        b
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageRow {
    pub items: Vec<ImageItem>,
    pub ratios: Vec<f32>,
}

impl ImageRow {
    pub fn new(items: Vec<ImageItem>, ratios: Vec<f32>) -> Option<Self> {
        if !(MIN_IMAGE_ROW_COLS..=MAX_IMAGE_ROW_COLS).contains(&items.len()) {
            return None;
        }
        let mut row = Self { items, ratios };
        row.normalize_ratios();
        Some(row)
    }

    pub fn from_block(b: &Block) -> Option<Self> {
        if !matches!(b.kind, BlockKind::Grid)
            || !(MIN_IMAGE_ROW_COLS..=MAX_IMAGE_ROW_COLS).contains(&b.children.len())
        {
            return None;
        }
        let mut items = Vec::with_capacity(b.children.len());
        let mut ratios = Vec::with_capacity(b.children.len());
        for col in &b.children {
            let BlockKind::Column { ratio } = col.kind else { return None };
            if col.children.len() != 1 {
                return None;
            }
            let item = ImageItem::from_block(&col.children[0])?;
            items.push(item);
            ratios.push(ratio);
        }
        Self::new(items, ratios)
    }

    pub fn into_block(mut self) -> Block {
        self.normalize_ratios();
        let cols: Vec<Block> = self
            .items
            .into_iter()
            .zip(self.ratios)
            .map(|(item, ratio)| {
                Block::new(BlockKind::Column { ratio }, RichText::default()).with_children(vec![item.into_block()])
            })
            .collect();
        Block::new(BlockKind::Grid, RichText::default()).with_children(cols)
    }

    pub fn normalize_ratios(&mut self) {
        let n = self.items.len();
        if n == 0 {
            self.ratios.clear();
            return;
        }
        let valid = self.ratios.len() == n && self.ratios.iter().all(|r| r.is_finite() && *r > 0.);
        if !valid {
            let eq = 1. / n as f32;
            self.ratios = vec![eq; n];
            return;
        }
        let sum: f32 = self.ratios.iter().sum();
        if !sum.is_finite() || sum <= 1e-6 {
            let eq = 1. / n as f32;
            self.ratios = vec![eq; n];
            return;
        }
        for r in &mut self.ratios {
            *r /= sum;
        }
    }

    pub fn can_append(&self) -> bool {
        self.items.len() < MAX_IMAGE_ROW_COLS
    }

    pub fn insert_item(&mut self, index: usize, item: ImageItem) -> bool {
        if self.items.len() >= MAX_IMAGE_ROW_COLS {
            return false;
        }
        let at = index.min(self.items.len());
        let share = 1. / (self.items.len() as f32 + 1.);
        for r in &mut self.ratios {
            *r *= 1. - share;
        }
        self.items.insert(at, item);
        self.ratios.insert(at, share);
        self.normalize_ratios();
        true
    }

    pub fn remove_item(&mut self, index: usize) -> Option<ImageItem> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);
        if index < self.ratios.len() {
            self.ratios.remove(index);
        }
        self.normalize_ratios();
        Some(removed)
    }

    pub fn unwrap_single(mut self) -> Option<ImageItem> {
        (self.items.len() == 1).then(|| self.items.remove(0))
    }

    pub fn adjust_divider(&mut self, gap: usize, delta_ratio: f32) -> bool {
        if gap + 1 >= self.ratios.len() || !delta_ratio.is_finite() {
            return false;
        }
        let left = self.ratios[gap];
        let right = self.ratios[gap + 1];
        let pair = left + right;
        if pair < 2. * MIN_IMAGE_ROW_RATIO {
            return false;
        }
        let clamped = delta_ratio.clamp(MIN_IMAGE_ROW_RATIO - left, right - MIN_IMAGE_ROW_RATIO);
        self.ratios[gap] = left + clamped;
        self.ratios[gap + 1] = right - clamped;
        self.normalize_ratios();
        true
    }

    pub fn to_docxml(&self) -> String {
        crate::docxml::serialize_image_row_xml(self)
    }

    pub fn from_docxml(xml: &str) -> Option<Self> {
        crate::docxml::parse_image_row_xml(xml)
    }
}

pub const COUNTDOWN_COLORS: [&str; 7] = ["#F76964", "#FF8800", "#FFC60A", "#62D256", "#4E83FD", "#935AF6", "#BBBFC4"];

impl Default for Countdown {
    fn default() -> Self {
        Countdown {
            duration: 0.,
            start: 0,
            notify: true,
            color: COUNTDOWN_COLORS[1].into(),
            by_date: false,
            dhms: [0; 4],
            date: String::new(),
            time: String::new(),
        }
    }
}

impl Countdown {
    pub fn remaining(&self, now_ms: u64) -> u64 {
        if self.start == 0 {
            return 0;
        }
        let elapsed = (now_ms.saturating_sub(self.start) as f64 / 1000.).ceil();
        (self.duration.round() - elapsed).max(0.) as u64
    }

    pub fn ends_at(&self) -> Option<i64> {
        if self.start == 0 || !self.duration.is_finite() {
            return None;
        }
        let start = i64::try_from(self.start).ok()?;
        let rounded = self.duration.round();
        if rounded <= 0. {
            return Some(start);
        }
        if rounded >= (i64::MAX / 1000) as f64 {
            return None;
        }
        let r = rounded as i64;
        let delta = r.checked_sub(1)?.checked_mul(1000)?.checked_add(1)?;
        start.checked_add(delta)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub text: RichText,
    pub align: Align,
    pub bg: Option<ColorName>,
    pub children: Vec<Block>,
    pub folded: bool,
    pub comments: Vec<String>,
}

impl Block {
    pub fn is_toc(&self) -> bool {
        self.kind == BlockKind::Text && self.children.is_empty() && self.text.text.trim().eq_ignore_ascii_case("[toc]") && self.text.runs.iter().all(|r| r.marks == Marks::default())
    }

    pub fn new(kind: BlockKind, text: RichText) -> Self {
        Block {
            id: BlockId::new(),
            kind,
            text,
            align: Align::Left,
            bg: None,
            children: vec![],
            folded: false,
            comments: vec![],
        }
    }

    pub fn text(s: &str) -> Self {
        Block::new(BlockKind::Text, RichText::plain(s))
    }

    pub fn with_children(mut self, children: Vec<Block>) -> Self {
        self.children = children;
        self
    }

    pub fn embed(embed: EmbedBlock) -> Self {
        Block::new(
            BlockKind::Raw { tag: "figure".into(), xml: embed.to_docxml() },
            RichText::default(),
        )
    }

    pub fn as_embed(&self) -> Option<EmbedBlock> {
        let BlockKind::Raw { tag, xml } = &self.kind else { return None };
        if tag != "figure" {
            return None;
        }
        EmbedBlock::from_docxml(xml)
    }

    pub fn set_embed(&mut self, embed: EmbedBlock) {
        self.kind = BlockKind::Raw { tag: "figure".into(), xml: embed.to_docxml() };
        self.text = RichText::default();
    }

    pub fn image_row(row: ImageRow) -> Self {
        row.into_block()
    }

    pub fn as_image_row(&self) -> Option<ImageRow> {
        ImageRow::from_block(self)
    }

    pub fn fresh_ids(&self) -> Block {
        let mut b = self.clone();
        fn walk(b: &mut Block) {
            b.id = BlockId::new();
            for c in &mut b.children {
                walk(c);
            }
            if let BlockKind::Table(t) = &mut b.kind {
                for row in &mut t.rows {
                    for cell in row {
                        for c in &mut cell.blocks {
                            walk(c);
                        }
                    }
                }
            }
        }
        walk(&mut b);
        b
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub title: RichText,
    pub icon: Option<String>,
    pub cover: Option<Cover>,
    pub blocks: Vec<Block>,
    pub props: Option<String>,
    pub comments: Vec<crate::comments::Thread>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub src: String,
    pub x: f32,
    pub y: f32,
}

impl Default for Document {
    fn default() -> Self {
        Document {
            title: RichText::default(),
            icon: None,
            cover: None,
            blocks: vec![Block::text("")],
            props: None,
            comments: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DocLink {
    pub target: String,
    pub block: usize,
    pub line: Vec<(String, Option<String>)>,
}

fn link_line(t: &RichText) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = vec![];
    for (r, m) in t.spans() {
        let seg = &t.text[r];
        match m.inline.as_ref().and_then(Inline::doc_link) {
            Some(l) => out.push((l.title.clone(), Some(l.id.clone()))),
            None => {
                let s = match m.inline.as_ref().and_then(Inline::equation) {
                    Some(src) => src.to_string(),
                    None => seg.replace(['\u{fffc}', '\n'], " "),
                };
                match out.last_mut() {
                    Some((p, None)) => p.push_str(&s),
                    _ => out.push((s, None)),
                }
            }
        }
    }
    out
}

impl Document {
    pub fn is_blank(&self) -> bool {
        self.title.is_empty()
            && self.icon.is_none()
            && self.cover.is_none()
            && matches!(self.blocks.as_slice(), [b] if matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty())
    }

    pub fn tags(&self) -> Vec<String> {
        let mut out = self.props.as_deref().map(crate::props::tags).unwrap_or_default();
        fn walk(blocks: &[Block], out: &mut Vec<String>) {
            for b in blocks {
                if !matches!(b.kind, BlockKind::Code { .. }) && b.text.text.contains('#') {
                    for (r, m) in b.text.spans() { if !m.code && m.link.is_none() { crate::props::body_tags(&b.text.text[r], out) } }
                }
                walk(&b.children, out);
                if let BlockKind::Table(t) = &b.kind { for c in t.rows.iter().flatten() { walk(&c.blocks, out) } }
            }
        }
        walk(&self.blocks, &mut out);
        out
    }

    pub fn aliases(&self) -> Vec<String> { self.props.as_deref().map(crate::props::aliases).unwrap_or_default() }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        fn walk(blocks: &[Block], out: &mut String) {
            for b in blocks {
                if !b.text.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&b.text.plain_text());
                }
                walk(&b.children, out);
                if let BlockKind::Board(bd) = &b.kind {
                    let t = bd.plain_text();
                    if !t.is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&t);
                    }
                }
                if let Some(embed) = b.as_embed() {
                    let t = embed.to_markdown();
                    if !t.is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&t);
                    }
                }
                if let BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            walk(&cell.blocks, out);
                        }
                    }
                }
            }
        }
        walk(&self.blocks, &mut out);
        out
    }

    pub fn for_each_block_mut(&mut self, mut f: impl FnMut(&mut Block)) {
        fn walk(blocks: &mut [Block], f: &mut dyn FnMut(&mut Block)) {
            for b in blocks {
                f(b);
                walk(&mut b.children, f);
                if let BlockKind::Table(t) = &mut b.kind {
                    t.rows.iter_mut().flatten().for_each(|cell| walk(&mut cell.blocks, f));
                }
            }
        }
        walk(&mut self.blocks, &mut f);
    }

    pub fn for_each_block(&self, mut f: impl FnMut(&Block)) {
        fn walk(blocks: &[Block], f: &mut dyn FnMut(&Block)) {
            for b in blocks {
                f(b);
                walk(&b.children, f);
                if let BlockKind::Table(t) = &b.kind {
                    for row in &t.rows {
                        for cell in row {
                            walk(&cell.blocks, f);
                        }
                    }
                }
            }
        }
        walk(&self.blocks, &mut f);
    }

    pub fn links(&self) -> Vec<String> {
        let mut out = vec![];
        self.for_each_block(|b| out.extend(b.text.runs.iter().filter_map(|r| r.marks.link.clone())));
        out
    }

    pub fn map_links(&mut self, f: &mut dyn FnMut(&str) -> Option<String>) -> bool {
        fn walk(blocks: &mut [Block], f: &mut dyn FnMut(&str) -> Option<String>, changed: &mut bool) {
            for b in blocks {
                if b.text.runs.iter().any(|r| r.marks.link.is_some()) {
                    let mut out = RichText::default();
                    for (r, m) in b.text.spans() {
                        let mut m = m.clone();
                        if let Some(new) = m.link.as_deref().and_then(&mut *f) { m.link = Some(new); *changed = true; }
                        out.push(&b.text.text[r], m);
                    }
                    b.text = out;
                }
                walk(&mut b.children, f, changed);
                if let BlockKind::Table(t) = &mut b.kind {
                    for row in &mut t.rows { for cell in row { walk(&mut cell.blocks, f, changed); } }
                }
            }
        }
        let mut changed = false;
        walk(&mut self.blocks, f, &mut changed);
        changed
    }

    pub fn reminders(&self) -> Vec<InlineReminder> {
        let mut out = vec![];
        self.for_each_block(|b| {
            out.extend(b.text.runs.iter().filter_map(|r| r.marks.inline.as_ref().and_then(Inline::reminder)).copied());
            if let BlockKind::Countdown(c) = &b.kind && c.notify && let Some(end) = c.ends_at() {
                out.push(InlineReminder {
                    expire: InlineReminder::COUNTDOWN_EXPIRE,
                    notify: end,
                    should_notify: true,
                    whole_day: false,
                });
            }
        });
        out
    }

    pub fn doc_links(&self) -> Vec<DocLink> {
        let mut out: Vec<DocLink> = vec![];
        let mut ord = 0;
        self.for_each_block(|b| {
            let here = ord;
            ord += 1;
            if !b.text.text.contains('\u{fffc}') {
                return;
            }
            let mut line: Option<Vec<(String, Option<String>)>> = None;
            for (_, m) in b.text.spans() {
                let Some(l) = m.inline.as_ref().and_then(Inline::doc_link) else { continue };
                if out.iter().any(|d| d.block == here && d.target == l.id) {
                    continue;
                }
                let line = line.get_or_insert_with(|| link_line(&b.text)).clone();
                out.push(DocLink { target: l.id.clone(), block: here, line });
            }
        });
        out
    }

    pub fn map_sources(&mut self, mut f: impl FnMut(&str) -> Option<String>) {
        fn walk(blocks: &mut [Block], f: &mut dyn FnMut(&str) -> Option<String>) {
            for b in blocks {
                match &mut b.kind {
                    BlockKind::Image { src, .. } => if let Some(new) = f(src) { *src = new },
                    BlockKind::File(file) if file.src_kind == "path" => if let Some(new) = f(&file.src) { file.src = new },
                    BlockKind::Table(t) => for cell in t.rows.iter_mut().flatten() { walk(&mut cell.blocks, f) },
                    _ => {}
                }
                for r in &mut b.text.runs {
                    let Some(inline) = r.marks.inline.as_mut() else { continue };
                    let InlineKind::File(file) = &mut inline.kind else { continue };
                    if file.src_kind != "path" { continue }
                    let Some(new) = f(&file.src) else { continue };
                    let attr = |s: &str| format!("path=\"{}\"", crate::docxml::esc_attr(s));
                    inline.xml = inline.xml.replacen(&attr(&file.src), &attr(&new), 1);
                    file.src = new;
                }
                walk(&mut b.children, f);
            }
        }
        if let Some(c) = self.cover.as_mut() && let Some(new) = f(&c.src) { c.src = new }
        walk(&mut self.blocks, &mut f);
    }

    pub fn asset_sources(&self) -> Vec<String> {
        let mut out = vec![];
        self.for_each_block(|b| {
            match &b.kind {
                BlockKind::Image { src, .. } => out.push(src.clone()),
                BlockKind::File(f) if f.src_kind == "path" => out.push(f.src.clone()),
                _ => {}
            }
            for r in &b.text.runs {
                if let Some(f) = r.marks.inline.as_ref().and_then(Inline::file)
                    && f.src_kind == "path"
                {
                    out.push(f.src.clone());
                }
            }
        });
        out
    }

    pub fn embed_targets(&self) -> Vec<String> {
        let mut out = vec![];
        self.for_each_block(|b| {
            if let Some(e) = b.as_embed() {
                out.push(e.target);
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_text_replace_and_marks() {
        let mut t = RichText::plain("hello world");
        t.update_marks(0..5, |m| m.bold = true);
        assert_eq!(t.runs.len(), 2);
        assert!(t.all_marks(0..5, |m| m.bold));
        t.replace(5..6, &RichText::plain(", "));
        assert_eq!(t.text, "hello, world");
        assert_eq!(t.runs.len(), 2);
        let tail = t.split_off(7);
        assert_eq!(tail.text, "world");
        assert_eq!(t.text, "hello, ");
        assert!(t.marks_at(3).bold);
        assert!(!t.marks_at(7).bold);
        assert!(t.marks_at(5).bold);
    }

    #[test]
    fn unsized_tables_fill_their_column() {
        let mut t = grid(2, 3);
        assert!(t.fits());
        assert_eq!(t.widths_in(700.5), vec![233., 233., 234.]);
        assert_eq!(t.widths_in(250.), vec![100.; 3], "narrower than the defaults: as before, scrolling");
        assert_eq!(t.widths_in(0.), vec![100.; 3]);
        t.col_widths[1] = 160.;
        assert!(!t.fits());
        assert_eq!(t.widths_in(700.), vec![100., 160., 100.], "a sized table keeps its widths");
    }

    #[test]
    fn nowrap_follows_its_column() {
        let mut t = grid(2, 3);
        t.set_nowrap([1], true);
        assert_eq!(t.nowrap, vec![false, true, false]);
        t.insert_col(0);
        assert!(t.nowrap(2) && !t.nowrap(1));
        t.move_cols(2..3, 0);
        assert!(t.nowrap(0));
        assert_eq!(t.nowrap.len(), 4);
        t.delete_cols(0..1);
        assert!(t.nowrap.is_empty(), "every column wraps: nothing kept");
        t.set_nowrap(0..9, true);
        assert_eq!(t.nowrap, vec![true; 3]);
        t.set_nowrap(0..3, false);
        assert!(t.nowrap.is_empty());
    }

    fn grid(nr: usize, nc: usize) -> Table {
        let rows = (0..nr)
            .map(|r| (0..nc).map(|c| TableCell { blocks: vec![Block::text(&format!("{r}{c}"))], ..TableCell::empty() }).collect())
            .collect();
        Table { col_widths: vec![100.; nc], header_rows: 0, header_col: false, caption: None, rows, nowrap: vec![] }
    }

    fn text(t: &Table, r: usize, c: usize) -> String {
        t.rows[r][c].blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>().join("+")
    }

    #[test]
    fn table_merge_insert_delete() {
        let mut t = grid(3, 3);
        t.merge(CellRange::span((0, 0), (1, 1)));
        assert_eq!((t.rows[0][0].rowspan, t.rows[0][0].colspan), (2, 2));
        assert_eq!(text(&t, 0, 0), "00+01+10+11");
        assert!(t.rows[1][1].is_covered());
        assert_eq!(t.origin(1, 1), (0, 0));
        assert_eq!(t.expand(CellRange::span((1, 1), (1, 2))), CellRange::span((0, 0), (1, 2)));
        t.insert_row(1);
        assert_eq!(t.rows.len(), 4);
        assert_eq!(t.rows[0][0].rowspan, 3);
        assert!(!t.rows[1][2].is_covered());
        t.insert_col(0);
        assert_eq!(t.ncols(), 4);
        assert_eq!(t.rows[0][1].colspan, 2);
        t.delete_rows(0..1);
        assert_eq!(t.rows[0][1].rowspan, 2);
        assert_eq!(text(&t, 0, 1), "00+01+10+11");
        t.delete_cols(1..2);
        assert_eq!(t.rows[0][1].colspan, 1);
        t.unmerge(0, 1);
        assert_eq!(t.cells().count(), 9);
    }

    #[test]
    fn richtext_inplace_ops_match_replace() {
        let bold = Marks { bold: true, ..Marks::default() };
        let italic = Marks { italic: true, ..Marks::default() };
        let mut base = RichText::default();
        base.push("hello ", Marks::default());
        base.push("bold", bold.clone());
        base.push(" 中文", italic.clone());

        for (at, ins, m) in [
            (0, "X", Marks::default()),
            (6, "!", bold.clone()),
            (6, "!", Marks::default()),
            (8, "mid", italic.clone()),
            (base.len(), "末", italic.clone()),
            (base.len(), "end", Marks::default()),
        ] {
            let mut a = base.clone();
            a.insert_plain(at, ins, m.clone());
            let mut b = base.clone();
            let mut piece = RichText::default();
            piece.push(ins, m);
            b.replace(at..at, &piece);
            assert_eq!(a, b, "insert at {at}");
        }

        let lens = [0, 3, 6, 8, 10, 11, 14, base.len()];
        for &lo in &lens {
            for &hi in &lens {
                if lo > hi { continue; }
                let mut a = base.clone();
                a.delete_range(lo..hi);
                let mut b = base.clone();
                b.replace(lo..hi, &RichText::default());
                assert_eq!(a, b, "delete {lo}..{hi}");

                let mut c = base.clone();
                c.replace_plain(lo..hi, "替换ab", bold.clone());
                let mut d = base.clone();
                let mut piece = RichText::default();
                piece.push("替换ab", bold.clone());
                d.replace(lo..hi, &piece);
                assert_eq!(c, d, "replace_plain {lo}..{hi}");
            }
        }
    }

    #[test]
    fn code_defaults_guard_isolates_and_restores_state() {
        let _outer = CodeDefaultsGuard::isolate();
        assert_eq!(last_code_lang(), crate::lang::PLAIN);
        assert_eq!(last_code_wrap(), None);
        assert!(!code_wrap());

        set_last_code_lang("Rust");
        set_last_code_wrap(Some(true));
        set_code_wrap(true);
        assert_eq!(last_code_lang(), "Rust");
        assert_eq!(last_code_wrap(), Some(true));
        assert!(code_wrap());

        {
            let _inner = CodeDefaultsGuard::isolate();
            assert_eq!(last_code_lang(), crate::lang::PLAIN);
            assert_eq!(last_code_wrap(), None);
            assert!(!code_wrap());
            set_last_code_lang("Bash");
            set_last_code_wrap(Some(false));
            assert_eq!(last_code_lang(), "Bash");
            assert_eq!(last_code_wrap(), Some(false));
        }

        assert_eq!(last_code_lang(), "Rust");
        assert_eq!(last_code_wrap(), Some(true));
        assert!(code_wrap());
    }

    #[test]
    fn countdowns_that_notify_are_reminders() {
        for d in [0.4, 1., 60.4, 61., 3601.6] {
            let c = Countdown { duration: d, start: 1_800_000_000_000, ..Default::default() };
            let end = c.ends_at().unwrap();
            assert_eq!(c.remaining(end as u64), 0, "{d}");
            if d.round() >= 1. { assert!(c.remaining(end as u64 - 1) > 0, "{d}") }
        }
        assert_eq!(Countdown::default().ends_at(), None);
        for bad in [
            Countdown { duration: 1e20, start: 1_800_000_000_000, ..Default::default() },
            Countdown { duration: f64::INFINITY, start: 1_800_000_000_000, ..Default::default() },
            Countdown { duration: f64::NEG_INFINITY, start: 1_800_000_000_000, ..Default::default() },
            Countdown { duration: f64::NAN, start: 1_800_000_000_000, ..Default::default() },
            Countdown { duration: 10., start: u64::MAX, ..Default::default() },
            Countdown { duration: 10., start: i64::MAX as u64 - 500, ..Default::default() },
        ] {
            assert_eq!(bad.ends_at(), None, "{bad:?}");
        }
        assert_eq!(Countdown { duration: -5., start: 1_800_000_000_000, ..Default::default() }.ends_at(), Some(1_800_000_000_000));
        let cd = |start: u64, notify: bool| format!("<countdown duration=\"61\" start-time=\"{start}\" notify=\"{notify}\" color=\"#FF8800\" timing=\"duration\"/>");
        let xml = format!(
            "<title>T</title><p>交付 <time expire-time=\"1761200000000\" notify-time=\"1761199700000\" should-notify=\"true\">x</time></p>{}{}{}",
            cd(1_800_000_000_000, true),
            cd(1_800_000_000_000, false),
            cd(0, true)
        );
        let rs = crate::docxml::parse(&xml).unwrap().reminders();
        assert_eq!(rs.len(), 2, "{rs:?}");
        assert!(!rs[0].is_countdown() && rs[0].notify == 1_761_199_700_000);
        assert!(rs[1].is_countdown());
        assert_eq!(rs[1], InlineReminder { expire: InlineReminder::COUNTDOWN_EXPIRE, notify: 1_800_000_060_001, should_notify: true, whole_day: false });
    }

    #[test]
    fn embed_block_model_and_clamping() {
        let e = EmbedBlock::new("notes/plan.md", EmbedView::Preview)
            .with_height(950.)
            .with_title("Quarterly Plan")
            .with_raw_wiki("![[plan]]");
        assert_eq!(e.clamped_height(), EMBED_MAX_HEIGHT);
        assert_eq!(e.display_title(), "Quarterly Plan");
        assert_eq!(e.to_markdown(), "![[plan]]");
        let low = EmbedBlock::new("board.excalidraw", EmbedView::Card).with_height(40.);
        assert_eq!(low.clamped_height(), EMBED_MIN_HEIGHT);
        assert_eq!(low.display_title(), "board");
        let b = Block::embed(e.clone());
        let parsed = b.as_embed().expect("embed block");
        assert_eq!(parsed.target, "notes/plan.md");
        assert_eq!(parsed.view, EmbedView::Preview);
        assert_eq!(parsed.height, Some(EMBED_MAX_HEIGHT));
        assert_eq!(parsed.title.as_deref(), Some("Quarterly Plan"));
        assert_eq!(parsed.raw_wiki.as_deref(), Some("![[plan]]"));
    }

    #[test]
    fn image_row_model_ratios_cap_and_unwrap() {
        assert!(ImageRow::new(vec![ImageItem::new("a.png")], vec![1.]).is_none());
        assert!(ImageRow::new((0..6).map(|i| ImageItem::new(format!("{i}.png"))).collect(), vec![]).is_none());
        let mut row = ImageRow::new(vec![ImageItem::new("a.png"), ImageItem::new("b.png")], vec![2., 6.]).unwrap();
        assert!((row.ratios[0] - 0.25).abs() < 1e-5);
        assert!((row.ratios[1] - 0.75).abs() < 1e-5);
        assert!(row.adjust_divider(0, 0.25));
        assert!((row.ratios[0] - 0.5).abs() < 1e-5);
        assert!(row.insert_item(2, ImageItem::new("c.png")));
        assert!(row.insert_item(3, ImageItem::new("d.png")));
        assert!(row.insert_item(4, ImageItem::new("e.png")));
        assert!(!row.can_append());
        assert!(!row.insert_item(5, ImageItem::new("f.png")));
        assert_eq!(row.items.len(), MAX_IMAGE_ROW_COLS);
        let blk = Block::image_row(row.clone());
        let back = blk.as_image_row().unwrap();
        assert_eq!(back.items.len(), 5);
        let sum: f32 = back.ratios.iter().sum();
        assert!((sum - 1.).abs() < 1e-5);
        let mut pair = ImageRow::new(vec![ImageItem::new("x.png"), ImageItem::new("y.png")], vec![]).unwrap();
        assert_eq!(pair.remove_item(0).unwrap().src, "x.png");
        let solo = pair.unwrap_single().unwrap();
        assert_eq!(solo.src, "y.png");
    }
}
