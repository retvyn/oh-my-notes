use super::field;
use super::model::*;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const DAY: i64 = 86_400_000;
const SEP: char = '\u{1f}';
const NONE: &str = "∅";
const CHECKED: &str = "已勾选";
const UNCHECKED: &str = "未勾选";

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Group(Group),
    Record(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub level: usize,
    pub field: FieldId,
    pub label: String,
    pub value: Value,
    pub key: String,
    pub count: usize,
    pub folded: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewResult {
    pub rows: Vec<Row>,
    pub records: Vec<usize>,
}

pub fn run(base: &Base, t: &Table, view: &View) -> ViewResult {
    let (records, levels) = ordered(base, t, view, true);
    let mut rows = Vec::with_capacity(records.len());
    emit(&levels, 0, &records, None, &view.opts.folded, &mut rows);
    ViewResult { rows, records }
}

fn ordered<'a>(base: &'a Base, t: &'a Table, view: &View, grouped: bool) -> (Vec<usize>, Vec<Level<'a>>) {
    let (o, n) = (&view.opts, t.records.len());
    let sieve = Sieve::new(base, t, &o.filter, field::today());
    let mut recs: Vec<usize> = if sieve.checks.is_empty() { (0..n).collect() } else { (0..n).filter(|i| sieve.pass(&t.records[*i])).collect() };
    let levels: Vec<Level> = if grouped { o.groups.iter().take(3).filter_map(|g| Level::new(base, t, *g, &recs)).collect() } else { vec![] };
    let keys: Vec<(Vec<Key>, bool)> = o.sorts.iter().filter_map(|s| {
        let texts = Texts::new(base, t.field(s.field)?);
        let mut keys = vec![Key::Empty; n];
        for &i in &recs { keys[i] = sort_key(&texts, t.records[i].get(s.field)); }
        Some((keys, s.desc))
    }).collect();
    if !levels.is_empty() || !keys.is_empty() {
        recs.sort_by(|&a, &b| {
            for l in &levels { match l.of[a].cmp(&l.of[b]) { Ordering::Equal => {} o => return o } }
            for (k, desc) in &keys { match k[a].cmp(&k[b], *desc) { Ordering::Equal => {} o => return o } }
            Ordering::Equal
        });
    }
    (recs, levels)
}

fn emit(levels: &[Level], depth: usize, recs: &[usize], path: Option<&str>, folded: &HashSet<String>, rows: &mut Vec<Row>) {
    let Some(l) = levels.get(depth) else { return rows.extend(recs.iter().map(|i| Row::Record(*i))) };
    let mut i = 0;
    while i < recs.len() {
        let g = l.of[recs[i]];
        let j = i + recs[i..].iter().position(|r| l.of[*r] != g).unwrap_or(recs.len() - i);
        let label = &l.labels[g as usize];
        let part = if label.is_empty() { NONE } else { label };
        let key = match path { Some(p) => format!("{p}{SEP}{part}"), None => part.to_string() };
        let shut = folded.contains(&key);
        rows.push(Row::Group(Group { level: depth, field: l.f.id, label: label.clone(), value: l.values[g as usize].clone(), key: key.clone(), count: j - i, folded: shut }));
        if !shut { emit(levels, depth + 1, &recs[i..j], Some(&key), folded, rows); }
        i = j;
    }
}

struct Texts<'a> {
    base: &'a Base,
    f: &'a Field,
    titles: Option<HashMap<RecId, String>>,
}

impl<'a> Texts<'a> {
    fn new(base: &'a Base, f: &'a Field) -> Self {
        let other = if f.ty == FieldType::Link { f.opts.link_table.and_then(|id| base.table(id)) } else { None };
        Texts { base, f, titles: other.map(|o| o.records.iter().map(|r| (r.id, o.title(r))).collect()) }
    }

    fn of<'v>(&self, v: &'v Value) -> Cow<'v, str> {
        match (v, &self.titles) {
            (Value::Empty, _) => Cow::Borrowed(""),
            (Value::Text(s), _) if self.f.ty == FieldType::Note => Cow::Borrowed(field::note_title(s)),
            (Value::Text(s), _) => Cow::Borrowed(s),
            (Value::Links(ids), Some(titles)) => Cow::Owned(ids.iter().map(|id| match titles.get(id) {
                Some(t) if !t.is_empty() => t.clone(),
                Some(_) => "未命名记录".into(),
                None => format!("#{id}"),
            }).collect::<Vec<_>>().join(", ")),
            _ => Cow::Owned(field::display_in(self.base, self.f, v)),
        }
    }
}

fn lower(s: &str) -> Cow<'_, str> {
    if s.bytes().any(|b| b.is_ascii_uppercase() || b >= 0x80) { Cow::Owned(s.to_lowercase()) } else { Cow::Borrowed(s) }
}

fn natural(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2 + 1);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if !c.is_ascii_digit() { out.extend(c.to_lowercase()); continue; }
        let mut run = String::new();
        if c != '0' { run.push(c); }
        while let Some(d) = it.peek().copied().filter(char::is_ascii_digit) {
            if d != '0' || !run.is_empty() { run.push(d); }
            it.next();
        }
        out.push('0');
        out.push(char::from_u32(run.len().min(0xD000) as u32 + 1).unwrap_or('\u{1}'));
        out.push_str(&run);
    }
    out.push('\0');
    out.push_str(s);
    out
}

pub fn ops_for(ty: FieldType) -> &'static [FilterOp] {
    use FilterOp::*;
    match ty {
        FieldType::Checkbox => &[Is],
        FieldType::Attachment => &[Empty, NotEmpty],
        FieldType::Formula | FieldType::Lookup => &[Is, IsNot, Contains, NotContains, Gt, Ge, Lt, Le, Empty, NotEmpty],
        t if t.is_date() => &[Is, Before, After, Empty, NotEmpty],
        t if t.numeric() => &[Is, IsNot, Gt, Ge, Lt, Le, Empty, NotEmpty],
        _ => &[Is, IsNot, Contains, NotContains, Empty, NotEmpty],
    }
}

enum Test {
    Blank(bool),
    Check(bool),
    Num { op: FilterOp, n: f64 },
    Select { op: FilterOp, ids: Vec<OptId>, known: bool },
    Date { op: FilterOp, start: i64, end: i64 },
    Text { op: FilterOp, needle: String, num: Option<f64>, day: Option<i64> },
}

struct Check<'a> {
    texts: Texts<'a>,
    test: Test,
}

fn number(f: &Field, s: &str) -> Option<f64> {
    let n = field::parse_number(s)?;
    Some(if f.ty == FieldType::Progress && !s.ends_with('%') { n / 100. } else { n })
}

fn date_range(c: &Cond, today: i64) -> Option<(i64, i64)> {
    let (d, value) = (c.date, c.value.trim());
    let days = match c.days() { Some(n) => n.parse::<u16>().ok().map(i64::from), None => Some(7) };
    let week = today - (today.div_euclid(DAY) + 3).rem_euclid(7) * DAY;
    let month = |k: i64| {
        let (y, m, ..) = field::date_parts(today);
        let n = y * 12 + m as i64 - 1 + k;
        field::date_ms(n.div_euclid(12), n.rem_euclid(12) as u32 + 1, 1, 0, 0)
    };
    Some(match d {
        DateRef::Exact => { let s = field::parse_date(value)?.div_euclid(DAY) * DAY; (s, s + DAY) }
        DateRef::Today => (today, today + DAY),
        DateRef::Tomorrow => (today + DAY, today + 2 * DAY),
        DateRef::Yesterday => (today - DAY, today),
        DateRef::ThisWeek => (week, week + 7 * DAY),
        DateRef::LastWeek => (week - 7 * DAY, week),
        DateRef::NextWeek => (week + 7 * DAY, week + 14 * DAY),
        DateRef::ThisMonth => (month(0), month(1)),
        DateRef::LastMonth => (month(-1), month(0)),
        DateRef::NextMonth => (month(1), month(2)),
        DateRef::Past7 => (today - days?.max(0) * DAY, today + DAY),
        DateRef::Next7 => (today, today + (days?.max(0) + 1) * DAY),
        DateRef::Past30 => (today - 30 * DAY, today + DAY),
        DateRef::Next30 => (today, today + 31 * DAY),
    })
}

pub fn cond_active(base: &Base, t: &Table, c: &Cond, today: i64) -> bool { compile(base, t, c, today).is_some() }

fn compile<'a>(base: &'a Base, t: &'a Table, c: &Cond, today: i64) -> Option<Check<'a>> {
    use FilterOp::*;
    let f = t.field(c.field)?;
    let value = c.value.trim();
    let date = f.ty.is_date();
    let op = match c.op { Before if !date => Lt, After if !date => Gt, op => op };
    let by_text = matches!(op, Contains | NotContains);
    let test = match op {
        Empty => Test::Blank(true),
        NotEmpty => Test::Blank(false),
        _ if date && !by_text => { let (start, end) = date_range(c, today)?; Test::Date { op, start, end } }
        _ if value.is_empty() => return None,
        _ if f.ty == FieldType::Checkbox => Test::Check(field::parse(f, value).is_empty() == (op == IsNot)),
        _ if f.ty.numeric() && !by_text => Test::Num { op, n: number(f, value)? },
        _ if f.ty.select() => {
            let names = field::split_list(value);
            let mut ids: Vec<OptId> = names.iter().filter_map(|n| f.option_named(n)).map(|o| o.id).collect();
            let known = ids.len() == names.len();
            ids.sort_unstable();
            ids.dedup();
            Test::Select { op, ids, known }
        }
        _ => {
            let typed = matches!(f.ty, FieldType::Formula | FieldType::Lookup);
            let num = if typed { field::parse_number(value) } else { None };
            let day = if typed { field::parse_date(value).map(|d| d.div_euclid(DAY) * DAY) } else { None };
            if !by_text && !matches!(op, Is | IsNot) && num.is_none() && day.is_none() { return None; }
            Test::Text { op, needle: value.to_lowercase(), num, day }
        }
    };
    Some(Check { texts: Texts::new(base, f), test })
}

fn num_test(op: FilterOp, x: Option<f64>, n: f64) -> bool {
    use FilterOp::*;
    let eq = x.is_some_and(|x| (x - n).abs() <= 1e-9 * x.abs().max(n.abs()).max(1.));
    match (op, x) {
        (Is, _) => eq,
        (IsNot, _) => !eq,
        (Gt, Some(x)) => x > n && !eq,
        (Ge, Some(x)) => x >= n || eq,
        (Lt, Some(x)) => x < n && !eq,
        (Le, Some(x)) => x <= n || eq,
        _ => false,
    }
}

fn date_test(op: FilterOp, ms: i64, start: i64, end: i64) -> bool {
    use FilterOp::*;
    match op {
        Is => start <= ms && ms < end,
        IsNot => ms < start || ms >= end,
        Before | Lt => ms < start,
        After | Gt => ms >= end,
        Ge => ms >= start,
        Le => ms < end,
        _ => false,
    }
}

impl Check<'_> {
    fn pass(&self, r: &Record) -> bool {
        use FilterOp::*;
        let v = r.get(self.texts.f.id);
        match &self.test {
            Test::Blank(want) => v.is_empty() == *want,
            Test::Check(want) => matches!(v, Value::Bool(true)) == *want,
            Test::Num { op, n } => num_test(*op, match v { Value::Number(x) => Some(*x), _ => None }, *n),
            Test::Date { op, start, end } => match v { Value::Date(ms) => date_test(*op, *ms, *start, *end), _ => *op == IsNot },
            Test::Select { op, ids, known } => {
                let cell: &[OptId] = match v { Value::Select(c) => c, _ => &[] };
                let same = || *known && cell.len() == ids.len() && ids.iter().all(|id| cell.contains(id));
                let any = || cell.iter().any(|id| ids.contains(id));
                match op { Is => same(), IsNot => !same(), Contains => any(), NotContains => !any(), _ => false }
            }
            Test::Text { op, needle, num, day } => match (v, num, day) {
                (Value::Number(x), Some(n), _) if !matches!(op, Contains | NotContains) => num_test(*op, Some(*x), *n),
                (Value::Date(ms), _, Some(d)) if !matches!(op, Contains | NotContains) => date_test(*op, *ms, *d, *d + DAY),
                _ => {
                    let s = self.texts.of(v);
                    let s = lower(&s);
                    match op { Is => s == *needle, IsNot => s != *needle, Contains => s.contains(needle.as_str()), NotContains => !s.contains(needle.as_str()), _ => false }
                }
            },
        }
    }
}

struct Sieve<'a> {
    all: bool,
    checks: Vec<Check<'a>>,
}

impl<'a> Sieve<'a> {
    fn new(base: &'a Base, t: &'a Table, f: &Filter, today: i64) -> Self {
        Sieve { all: f.all, checks: f.conds.iter().filter_map(|c| compile(base, t, c, today)).collect() }
    }

    fn pass(&self, r: &Record) -> bool {
        self.checks.is_empty() || if self.all { self.checks.iter().all(|c| c.pass(r)) } else { self.checks.iter().any(|c| c.pass(r)) }
    }
}

pub fn matches(base: &Base, t: &Table, r: &Record, c: &Cond, today: i64) -> bool {
    compile(base, t, c, today).is_none_or(|c| c.pass(r))
}

pub fn passes(base: &Base, t: &Table, r: &Record, f: &Filter, today: i64) -> bool {
    Sieve::new(base, t, f, today).pass(r)
}

pub fn row_color(base: &Base, t: &Table, r: &Record, view: &View, today: i64) -> Option<u8> {
    view.opts.colors.iter().find(|rule| { let s = Sieve::new(base, t, &rule.filter, today); !s.checks.is_empty() && s.pass(r) }).map(|rule| rule.color)
}

#[derive(Clone, Debug, PartialEq)]
enum Key {
    Num(f64),
    Str(String),
    Empty,
}

impl Key {
    fn cmp(&self, other: &Key, desc: bool) -> Ordering {
        let o = match (self, other) {
            (Key::Empty, Key::Empty) => return Ordering::Equal,
            (Key::Empty, _) => return Ordering::Greater,
            (_, Key::Empty) => return Ordering::Less,
            (Key::Num(a), Key::Num(b)) => a.total_cmp(b),
            (Key::Str(a), Key::Str(b)) => a.cmp(b),
            (Key::Num(_), Key::Str(_)) => Ordering::Less,
            (Key::Str(_), Key::Num(_)) => Ordering::Greater,
        };
        if desc { o.reverse() } else { o }
    }
}

fn sort_key(texts: &Texts, v: &Value) -> Key {
    let f = texts.f;
    if f.ty == FieldType::Checkbox { return Key::Num(matches!(v, Value::Bool(true)) as u8 as f64); }
    if v.is_empty() { return Key::Empty; }
    match v {
        Value::Number(n) => Key::Num(*n + 0.),
        Value::Date(d) => Key::Num(*d as f64),
        Value::Bool(_) => Key::Num(1.),
        Value::Select(ids) => match f.opts.options.iter().position(|o| o.id == ids[0]) {
            Some(i) => Key::Num(i as f64),
            None => Key::Str(natural(&texts.of(v))),
        },
        _ => Key::Str(natural(&texts.of(v))),
    }
}

struct Level<'a> {
    f: &'a Field,
    labels: Vec<String>,
    values: Vec<Value>,
    of: Vec<u32>,
}

impl<'a> Level<'a> {
    fn new(base: &'a Base, t: &'a Table, by: SortBy, recs: &[usize]) -> Option<Self> {
        let f = t.field(by.field)?;
        let texts = Texts::new(base, f);
        let mut index: HashMap<String, u32> = HashMap::new();
        let (mut labels, mut values, mut keys): (Vec<String>, Vec<Value>, Vec<Key>) = (vec![], vec![], vec![]);
        let mut of = vec![0u32; t.records.len()];
        for &i in recs {
            let v = t.records[i].get(f.id);
            let label = match v {
                _ if f.ty == FieldType::Checkbox => if matches!(v, Value::Bool(true)) { CHECKED } else { UNCHECKED }.to_string(),
                _ if v.is_empty() => String::new(),
                Value::Date(ms) => field::format_date(ms.div_euclid(DAY) * DAY, f.opts.date, false),
                _ => texts.of(v).into_owned(),
            };
            of[i] = match index.get(&label) {
                Some(g) => *g,
                None => {
                    let value = match v {
                        _ if f.ty == FieldType::Checkbox => Value::Bool(matches!(v, Value::Bool(true))),
                        _ if label.is_empty() => Value::Empty,
                        Value::Date(ms) => Value::Date(ms.div_euclid(DAY) * DAY),
                        _ => v.clone(),
                    };
                    keys.push(sort_key(&texts, &value));
                    values.push(value);
                    labels.push(label.clone());
                    index.insert(label, labels.len() as u32 - 1);
                    labels.len() as u32 - 1
                }
            };
        }
        let mut order: Vec<usize> = (0..labels.len()).collect();
        order.sort_by(|&a, &b| keys[a].cmp(&keys[b], by.desc).then_with(|| { let o = field::text_cmp(&labels[a], &labels[b]); if by.desc { o.reverse() } else { o } }));
        let mut rank = vec![0u32; order.len()];
        for (r, g) in order.iter().enumerate() { rank[*g] = r as u32; }
        for &i in recs { of[i] = rank[of[i] as usize]; }
        let labels = order.iter().map(|g| std::mem::take(&mut labels[*g])).collect();
        let values = order.iter().map(|g| std::mem::take(&mut values[*g])).collect();
        Some(Level { f, labels, values, of })
    }
}

pub fn kanban(base: &Base, t: &Table, view: &View) -> Vec<(Option<OptId>, Vec<usize>)> {
    let (records, _) = ordered(base, t, view, false);
    let Some(f) = view.opts.stack.and_then(|id| t.field(id)) else { return vec![(None, records)] };
    let mut cols: Vec<(Option<OptId>, Vec<usize>)> = std::iter::once((None, vec![])).chain(f.opts.options.iter().map(|o| (Some(o.id), vec![]))).collect();
    let at: HashMap<OptId, usize> = f.opts.options.iter().enumerate().map(|(i, o)| (o.id, i + 1)).collect();
    for i in records {
        let col = match t.records[i].get(f.id) { Value::Select(ids) => ids.first().and_then(|id| at.get(id)).copied().unwrap_or(0), _ => 0 };
        cols[col].1.push(i);
    }
    cols
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateSpan {
    pub rec_idx: usize,
    pub start_day: i64,
    pub end_day: i64,
}

pub fn date_spans(base: &Base, t: &Table, view: &View) -> (Vec<DateSpan>, Vec<usize>) {
    let (records, _) = ordered(base, t, view, false);
    let start_f = view.opts.date.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()).map(|f| f.id);
    let end_f = view.opts.end.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()).map(|f| f.id);
    if start_f.is_none() && end_f.is_none() { return (vec![], records); }
    let day_of = |r: &Record, fid: Option<FieldId>| fid.and_then(|id| match r.get(id) { Value::Date(ms) => Some(ms.div_euclid(DAY)), _ => None });
    let (mut spans, mut unscheduled) = (Vec::new(), Vec::new());
    for i in records {
        let r = &t.records[i];
        match (day_of(r, start_f), day_of(r, end_f)) {
            (Some(s), Some(e)) => spans.push(DateSpan { rec_idx: i, start_day: s, end_day: e.max(s) }),
            (Some(s), None) => spans.push(DateSpan { rec_idx: i, start_day: s, end_day: s }),
            (None, Some(e)) => spans.push(DateSpan { rec_idx: i, start_day: e, end_day: e }),
            (None, None) => unscheduled.push(i),
        }
    }
    (spans, unscheduled)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarBar {
    pub rec_idx: usize,
    pub col_start: usize,
    pub col_span: usize,
    pub lane: usize,
    pub starts_here: bool,
    pub ends_here: bool,
}

pub fn calendar_week_bars(spans: &[DateSpan], week_start_day: i64) -> Vec<CalendarBar> {
    let week_end_day = week_start_day + 6;
    let mut items: Vec<(usize, usize, usize, bool, bool, usize)> = spans.iter().enumerate().filter_map(|(ord, s)| {
        if s.end_day < week_start_day || s.start_day > week_end_day { return None; }
        let c0 = (s.start_day.max(week_start_day) - week_start_day) as usize;
        let c1 = (s.end_day.min(week_end_day) - week_start_day) as usize;
        Some((s.rec_idx, c0, c1 - c0 + 1, s.start_day >= week_start_day, s.end_day <= week_end_day, ord))
    }).collect();
    items.sort_by_key(|&(_, col_start, col_span, _, _, ord)| (col_start, std::cmp::Reverse(col_span), ord));
    let mut lane_ends: Vec<usize> = vec![];
    let mut out = Vec::with_capacity(items.len());
    for (rec_idx, col_start, col_span, starts_here, ends_here, _) in items {
        let col_end = col_start + col_span;
        let lane = match lane_ends.iter().position(|&end| end <= col_start) {
            Some(i) => { lane_ends[i] = col_end; i }
            None => { lane_ends.push(col_end); lane_ends.len() - 1 }
        };
        out.push(CalendarBar { rec_idx, col_start, col_span, lane, starts_here, ends_here });
    }
    out
}

pub fn defaults_for(t: &Table, view: &View, group: Option<&Group>) -> Vec<(FieldId, Value)> {
    fn put(out: &mut Vec<(FieldId, Value)>, f: &Field, v: Value) {
        if f.ty.computed() || v.is_empty() { return; }
        out.retain(|(id, _)| *id != f.id);
        out.push((f.id, v));
    }
    let mut out = vec![];
    let filter = &view.opts.filter;
    if filter.all || filter.conds.len() == 1 {
        for c in &filter.conds {
            let Some(f) = t.field(c.field) else { continue };
            let v = match c.op {
                FilterOp::Is if f.ty.is_date() => match c.date {
                    DateRef::Exact => field::parse(f, &c.value),
                    DateRef::Today | DateRef::Tomorrow | DateRef::Yesterday => date_range(c, field::today()).map(|(s, _)| Value::Date(s)).unwrap_or_default(),
                    _ => continue,
                },
                FilterOp::Is => field::parse(f, &c.value),
                FilterOp::Contains if f.ty.select() => {
                    let names = field::split_list(c.value.trim());
                    let ids = names.iter().filter_map(|n| f.option_named(n)).map(|o| o.id);
                    Value::Select(if f.ty == FieldType::SingleSelect { ids.take(1).collect() } else { ids.collect() })
                }
                _ => continue,
            };
            put(&mut out, f, v);
        }
    }
    if let Some(g) = group {
        let levels = view.opts.groups.iter().take(3).filter_map(|s| t.field(s.field));
        for (f, label) in levels.zip(g.key.split(SEP)).take(g.level) {
            let v = if f.ty == FieldType::Checkbox { Value::Bool(label == CHECKED) } else if label == NONE { Value::Empty } else { field::parse(f, label) };
            put(&mut out, f, v);
        }
        if let Some(f) = t.field(g.field) { put(&mut out, f, g.value.clone()); }
    }
    out
}

pub fn find(base: &Base, t: &Table, records: &[usize], fields: &[FieldId], needle: &str) -> Vec<(usize, FieldId)> {
    let needle = needle.to_lowercase();
    if needle.is_empty() { return vec![]; }
    let cols: Vec<Texts> = fields.iter().filter_map(|id| t.field(*id)).map(|f| Texts::new(base, f)).collect();
    let mut out = vec![];
    for &i in records {
        let Some(r) = t.records.get(i) else { continue };
        for c in &cols {
            let v = r.get(c.f.id);
            if !v.is_empty() && lower(&c.of(v)).contains(&needle) { out.push((i, c.f.id)); }
        }
    }
    out
}

pub fn stats_for(ty: FieldType) -> &'static [Stat] {
    use Stat::*;
    match ty {
        FieldType::Checkbox => &[Count, Checked, Unchecked],
        FieldType::Formula | FieldType::Lookup => &[Count, Filled, Empty, Unique, PercentFilled, PercentEmpty, Sum, Average, Min, Max],
        t if t.numeric() => &[Count, Filled, Empty, Unique, PercentFilled, PercentEmpty, Sum, Average, Min, Max],
        t if t.is_date() => &[Count, Filled, Empty, Unique, PercentFilled, PercentEmpty, Earliest, Latest],
        _ => &[Count, Filled, Empty, Unique, PercentFilled, PercentEmpty],
    }
}

fn percent(n: usize, of: usize) -> String {
    if of == 0 { return String::new(); }
    let s = format!("{:.2}", n as f64 * 100. / of as f64);
    format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
}

pub fn stat(base: &Base, t: &Table, f: &Field, records: &[usize], s: Stat) -> String {
    let cells = || records.iter().filter_map(|i| t.records.get(*i)).map(|r| r.get(f.id));
    let total = cells().count();
    let filled = || cells().filter(|v| !v.is_empty()).count();
    fn numbers(v: &Value, out: &mut Vec<f64>) {
        match v { Value::Number(n) => out.push(*n), Value::List(vs) => vs.iter().for_each(|v| numbers(v, out)), _ => {} }
    }
    let nums = || { let mut out = vec![]; cells().for_each(|v| numbers(v, &mut out)); out };
    let show = |n: f64| if f.ty == FieldType::AutoNumber { field::plain_number(n) } else { field::format_number(n, f) };
    let date = |d: Option<i64>| d.map(|ms| field::format_date(ms, f.opts.date, f.opts.time)).unwrap_or_default();
    let dates = || cells().filter_map(|v| match v { Value::Date(d) => Some(*d), _ => None });
    match s {
        Stat::Count => total.to_string(),
        Stat::Filled => filled().to_string(),
        Stat::Empty => (total - filled()).to_string(),
        Stat::Unique => {
            let texts = Texts::new(base, f);
            cells().filter(|v| !v.is_empty()).map(|v| texts.of(v)).collect::<HashSet<_>>().len().to_string()
        }
        Stat::PercentFilled => percent(filled(), total),
        Stat::PercentEmpty => percent(total - filled(), total),
        Stat::Sum => show(nums().iter().sum::<f64>() + 0.),
        Stat::Average => {
            let ns = nums();
            if ns.is_empty() { return String::new(); }
            let avg = ns.iter().sum::<f64>() / ns.len() as f64;
            let percent = f.opts.style == NumberStyle::Percent && !matches!(f.ty, FieldType::Currency | FieldType::Progress | FieldType::AutoNumber);
            match f.opts.precision {
                None if percent => format!("{}%", field::plain_number((avg * 1e4).round() / 1e2)),
                None => show((avg * 1e2).round() / 1e2),
                Some(_) => show(avg),
            }
        }
        Stat::Min => nums().into_iter().reduce(f64::min).map(show).unwrap_or_default(),
        Stat::Max => nums().into_iter().reduce(f64::max).map(show).unwrap_or_default(),
        Stat::Earliest => date(dates().min()),
        Stat::Latest => date(dates().max()),
        Stat::Checked => cells().filter(|v| matches!(v, Value::Bool(true))).count().to_string(),
        Stat::Unchecked => cells().filter(|v| !matches!(v, Value::Bool(true))).count().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FilterOp::*;

    const TEXT: FieldId = 1;
    const STATUS: FieldId = 2;
    const TAGS: FieldId = 3;
    const OWNER: FieldId = 4;
    const DUE: FieldId = 5;
    const QTY: FieldId = 6;
    const DONE: FieldId = 7;
    const PRICE: FieldId = 8;
    const PROGRESS: FieldId = 9;
    const STARS: FieldId = 10;
    const CALC: FieldId = 11;
    const FILES: FieldId = 12;
    const LINK: FieldId = 13;
    const URL: FieldId = 14;
    const AUTO: FieldId = 15;
    const CREATED: FieldId = 16;
    const LOOKUP: FieldId = 17;
    const PHONE: FieldId = 18;
    const EMAIL: FieldId = 19;
    const PLACE: FieldId = 20;
    const CODE: FieldId = 21;
    const EDITED: FieldId = 22;
    const TODO: OptId = 31;
    const DOING: OptId = 32;
    const FINISHED: OptId = 33;
    const RED: OptId = 41;
    const BLUE: OptId = 42;
    const GREEN: OptId = 43;
    const ZHANG: OptId = 51;
    const LI: OptId = 52;

    fn fld(id: FieldId, name: &str, ty: FieldType, options: &[(OptId, &str)]) -> Field {
        let mut opts = field::default_opts(ty);
        opts.options = options.iter().map(|(id, n)| SelectOption { id: *id, name: n.to_string(), color: 0 }).collect();
        Field { id, name: name.into(), ty, opts, desc: String::new() }
    }

    fn base(rows: Vec<Vec<(FieldId, Value)>>) -> Base {
        use FieldType::*;
        let mut t = Table { id: 1, name: "任务".into(), ..Default::default() };
        t.fields = vec![
            fld(TEXT, "名称", Text, &[]), fld(STATUS, "状态", SingleSelect, &[(TODO, "待办"), (DOING, "进行中"), (FINISHED, "完成")]),
            fld(TAGS, "标签", MultiSelect, &[(RED, "红"), (BLUE, "蓝"), (GREEN, "绿")]), fld(OWNER, "负责人", Person, &[(ZHANG, "张三"), (LI, "李四")]),
            fld(DUE, "截止", Date, &[]), fld(QTY, "数量", Number, &[]), fld(DONE, "完成", Checkbox, &[]), fld(PRICE, "金额", Currency, &[]),
            fld(PROGRESS, "进度", Progress, &[]), fld(STARS, "评分", Rating, &[]), fld(CALC, "公式", Formula, &[]), fld(FILES, "附件", Attachment, &[]),
            fld(LINK, "关联", Link, &[]), fld(URL, "链接", Url, &[]), fld(AUTO, "编号", AutoNumber, &[]), fld(CREATED, "创建时间", CreatedTime, &[]),
            fld(LOOKUP, "引用", Lookup, &[]), fld(PHONE, "电话", Phone, &[]), fld(EMAIL, "邮箱", Email, &[]), fld(PLACE, "地点", Location, &[]),
            fld(CODE, "条码", Barcode, &[]), fld(EDITED, "更新时间", ModifiedTime, &[]),
        ];
        t.field_mut(LINK).unwrap().opts.link_table = Some(2);
        for (i, cells) in rows.into_iter().enumerate() {
            let mut r = Record { id: i as u64 + 1, ..Default::default() };
            for (f, v) in cells { r.set(f, v); }
            t.records.push(r);
        }
        let mut other = Table { id: 2, name: "客户".into(), fields: vec![fld(1, "名称", Text, &[])], ..Default::default() };
        for (id, name) in [(1, "甲公司"), (2, "乙公司"), (3, "")] {
            let mut r = Record { id, ..Default::default() };
            r.set(1, s(name));
            other.records.push(r);
        }
        Base { tables: vec![t, other], ..Default::default() }
    }

    fn s(t: &str) -> Value { Value::Text(t.into()) }
    fn n(x: f64) -> Value { Value::Number(x) }
    fn sel(ids: &[OptId]) -> Value { Value::Select(ids.to_vec()) }
    fn ms(y: i64, m: u32, d: u32) -> i64 { field::date_ms(y, m, d, 0, 0) }
    fn day(y: i64, m: u32, d: u32) -> Value { Value::Date(ms(y, m, d)) }
    fn file(name: &str) -> Value { Value::Files(vec![Attachment { path: format!(".assets/{name}"), name: name.into() }]) }
    fn today() -> i64 { ms(2026, 11, 17) }
    fn cond(field: FieldId, op: FilterOp, value: &str) -> Cond { Cond { field, op, value: value.into(), date: DateRef::Exact } }
    fn view(set: impl FnOnce(&mut ViewOpts)) -> View {
        let mut v = View { id: 9, name: "表格".into(), ..Default::default() };
        set(&mut v.opts);
        v
    }
    fn asc(field: FieldId) -> SortBy { SortBy { field, desc: false } }
    fn desc(field: FieldId) -> SortBy { SortBy { field, desc: true } }

    fn hit(f: FieldId, v: Value, op: FilterOp, value: &str) -> bool {
        let b = base(vec![vec![(f, v)]]);
        matches(&b, &b.tables[0], &b.tables[0].records[0], &cond(f, op, value), today())
    }

    fn brief(r: &ViewResult) -> String {
        r.rows.iter().map(|row| match row {
            Row::Group(g) => format!("{}[{}:{}]{}", "·".repeat(g.level), g.label, g.count, if g.folded { "-" } else { "" }),
            Row::Record(i) => i.to_string(),
        }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn filter_operators_and_conditions_across_field_types() {
        use FieldType::*;
        for ty in [Text, Url, Phone, Email, Location, Barcode, Link, SingleSelect, MultiSelect, Person] { assert_eq!(ops_for(ty), &[Is, IsNot, Contains, NotContains, Empty, NotEmpty], "{ty:?}"); }
        for ty in [Number, Currency, Progress, Rating, AutoNumber] { assert_eq!(ops_for(ty), &[Is, IsNot, Gt, Ge, Lt, Le, Empty, NotEmpty], "{ty:?}"); }
        for ty in [Date, CreatedTime, ModifiedTime] { assert_eq!(ops_for(ty), &[Is, Before, After, Empty, NotEmpty], "{ty:?}"); }
        for ty in [Formula, Lookup] { assert_eq!(ops_for(ty), &[Is, IsNot, Contains, NotContains, Gt, Ge, Lt, Le, Empty, NotEmpty], "{ty:?}"); }
        assert_eq!((ops_for(Checkbox), ops_for(Attachment)), (&[Is][..], &[Empty, NotEmpty][..]));
        for ty in FieldType::ALL { assert!(!ops_for(*ty).is_empty()); }

        for f in [TEXT, URL, PHONE, EMAIL, PLACE, CODE] {
            assert!(hit(f, s("Hello World"), Is, "hello world") && !hit(f, s("Hello World"), Is, "hello") && hit(f, s("Hello World"), IsNot, "hello") && !hit(f, s("Hello World"), IsNot, "HELLO WORLD"), "{f}");
            assert!(hit(f, s("Hello World"), Contains, "LO WO") && !hit(f, s("Hello World"), Contains, "xyz") && hit(f, s("Hello World"), NotContains, "xyz") && !hit(f, s("Hello World"), NotContains, "world"));
            assert!(hit(f, Value::Empty, Empty, "") && !hit(f, s("x"), Empty, "") && hit(f, s("x"), NotEmpty, "") && !hit(f, Value::Empty, NotEmpty, "") && hit(f, Value::Empty, IsNot, "x") && !hit(f, Value::Empty, Is, "x") && hit(f, Value::Empty, NotContains, "x"));
        }
        assert!(hit(TEXT, s("中文 Ünï"), Contains, "ÜNÏ") && !hit(TEXT, s("1,000"), Is, "1000"));

        let links = Value::Links(vec![1, 2]);
        assert!(hit(LINK, links.clone(), Is, "甲公司, 乙公司") && hit(LINK, links.clone(), IsNot, "甲公司") && hit(LINK, links.clone(), Contains, "乙") && hit(LINK, links.clone(), NotContains, "丙"));
        assert!(hit(LINK, Value::Links(vec![3]), Is, "未命名记录") && hit(LINK, Value::Links(vec![9]), Contains, "#9") && hit(LINK, Value::Empty, Empty, "") && hit(LINK, links, NotEmpty, ""));
        assert!(hit(FILES, Value::Empty, Empty, "") && hit(FILES, file("a.png"), NotEmpty, "") && hit(FILES, file("Report.PDF"), Contains, "report") && hit(FILES, file("a.png"), Is, "A.PNG"));

        for f in [QTY, PRICE, STARS, AUTO] {
            assert!(hit(f, n(3.), Is, "3") && !hit(f, n(3.), Is, "4") && hit(f, n(3.), IsNot, "4") && hit(f, n(3.), Gt, "2") && !hit(f, n(3.), Gt, "3") && hit(f, n(3.), Ge, "3") && hit(f, n(3.), Lt, "4") && hit(f, n(3.), Le, "3"), "{f}");
            assert!(hit(f, Value::Empty, Empty, "") && hit(f, n(0.), NotEmpty, "") && hit(f, Value::Empty, IsNot, "3") && !hit(f, Value::Empty, Gt, "3"));
        }
        assert!(hit(PRICE, n(1234.5), Is, "¥1,234.50") && hit(QTY, n(0.1 + 0.2), Is, "0.3") && !hit(QTY, n(0.1 + 0.2), Gt, "0.3") && hit(QTY, n(-2.), Lt, "-1"));
        assert!(hit(PROGRESS, n(0.5), Is, "50") && hit(PROGRESS, n(0.5), Is, "50%") && !hit(PROGRESS, n(0.5), Is, "0.5") && hit(PROGRESS, n(0.5), Gt, "40") && hit(PROGRESS, n(0.5), Lt, "60%"));

        assert!(hit(STATUS, sel(&[TODO]), Is, "待办") && hit(STATUS, sel(&[TODO]), IsNot, "完成") && hit(STATUS, sel(&[TODO]), Contains, "完成, 待办") && !hit(STATUS, sel(&[TODO]), NotContains, "待办") && hit(STATUS, Value::Empty, IsNot, "待办") && !hit(STATUS, sel(&[TODO]), Is, "没有"));
        for (f, a, b, c, an, bn) in [(TAGS, RED, BLUE, GREEN, "红", "蓝"), (OWNER, ZHANG, LI, 99, "张三", "李四")] {
            let both = format!("{bn}，{an}");
            assert!(hit(f, sel(&[a, b]), Is, &both) && !hit(f, sel(&[a, b]), Is, an) && hit(f, sel(&[a, b]), IsNot, an) && hit(f, sel(&[a]), Contains, &both) && hit(f, sel(&[c]), NotContains, &both) && hit(f, Value::Empty, Empty, ""), "{f}");
        }
        for f in [DUE, CREATED, EDITED] {
            assert!(hit(f, Value::Date(field::date_ms(2026, 11, 17, 9, 30)), Is, "2026-11-17") && hit(f, day(2026, 11, 17), Is, "2026/11/17 08:00") && hit(f, day(2026, 11, 16), Before, "2026-11-17") && hit(f, day(2026, 11, 18), After, "2026-11-17") && !hit(f, Value::Empty, Is, "2026-11-17"), "{f}");
        }
        assert!(hit(DONE, Value::Bool(true), Is, "true") && hit(DONE, Value::Empty, Is, "false") && !hit(DONE, Value::Bool(true), Is, "false") && hit(DONE, Value::Empty, IsNot, "true"));
        for f in [CALC, LOOKUP] {
            assert!(hit(f, n(1200.), Is, "1,200") && hit(f, n(10.), Gt, "9") && hit(f, s("Abc"), Contains, "BC") && !hit(f, s("Abc"), Gt, "1") && hit(f, day(2026, 11, 17), Gt, "2026-11-16") && hit(f, Value::Error("#ERROR".into()), NotEmpty, "") && hit(f, Value::List(vec![s("a"), s("b")]), Is, "a, b"), "{f}");
        }
        for (f, op, value) in [(TEXT, Is, ""), (TEXT, Contains, "  "), (QTY, Gt, ""), (QTY, Gt, "abc"), (STATUS, Is, ""), (DUE, Before, "soon"), (DONE, Is, ""), (999, Is, "x")] {
            assert!(hit(f, Value::Empty, op, value), "{f} {op:?} {value:?}");
        }
        let b = base(vec![vec![(TEXT, s("apple")), (QTY, n(5.))], vec![(TEXT, s("banana")), (QTY, n(1.))], vec![(TEXT, s("cherry")), (QTY, n(9.))], vec![]]);
        let t = &b.tables[0];
        let pass = |all: bool, conds: Vec<Cond>| -> Vec<usize> { let f = Filter { all, conds }; (0..t.records.len()).filter(|i| passes(&b, t, &t.records[*i], &f, today())).collect() };
        assert_eq!((pass(true, vec![]), pass(true, vec![cond(TEXT, Contains, "a"), cond(QTY, Gt, "2")]), pass(false, vec![cond(TEXT, Contains, "a"), cond(QTY, Gt, "2")]), pass(false, vec![cond(TEXT, Contains, ""), cond(QTY, Gt, "2"), cond(999, Is, "x")])),
            (vec![0, 1, 2, 3], vec![0], vec![0, 1, 2], vec![0, 2]));
        assert_eq!(run(&b, t, &view(|o| o.filter = Filter { all: true, conds: vec![cond(QTY, Ge, "5")] })).rows, [Row::Record(0), Row::Record(2)]);
    }

    #[test]
    fn relative_dates() {
        use DateRef::*;
        let b = base(vec![vec![]]);
        let t = &b.tables[0];
        let on = |date: DateRef, op: FilterOp, d: i64| { let mut r = Record::default(); r.set(DUE, Value::Date(d)); matches(&b, t, &r, &Cond { field: DUE, op, value: String::new(), date }, today()) };
        let spans = [
            (Today, ms(2026, 11, 17), ms(2026, 11, 17)), (Tomorrow, ms(2026, 11, 18), ms(2026, 11, 18)), (Yesterday, ms(2026, 11, 16), ms(2026, 11, 16)),
            (ThisWeek, ms(2026, 11, 16), ms(2026, 11, 22)), (LastWeek, ms(2026, 11, 9), ms(2026, 11, 15)), (NextWeek, ms(2026, 11, 23), ms(2026, 11, 29)),
            (ThisMonth, ms(2026, 11, 1), ms(2026, 11, 30)), (LastMonth, ms(2026, 10, 1), ms(2026, 10, 31)), (NextMonth, ms(2026, 12, 1), ms(2026, 12, 31)),
            (Past7, ms(2026, 11, 10), ms(2026, 11, 17)), (Next7, ms(2026, 11, 17), ms(2026, 11, 24)),
            (Past30, ms(2026, 10, 18), ms(2026, 11, 17)), (Next30, ms(2026, 11, 17), ms(2026, 12, 17)),
        ];
        assert_eq!(spans.len() + 1, DateRef::ALL.len());
        for (date, first, last) in spans {
            let late = last + DAY - 60_000;
            assert!(on(date, Is, first) && on(date, Is, late) && !on(date, Is, first - 60_000) && !on(date, Is, last + DAY), "{date:?}");
            assert!(on(date, Before, first - 60_000) && !on(date, Before, first) && on(date, After, last + DAY) && !on(date, After, late), "{date:?}");
        }
        let n = |date: DateRef, value: &str, d: i64| { let (mut r, c) = (Record::default(), Cond { field: DUE, op: Is, value: value.into(), date }); r.set(DUE, Value::Date(d)); (cond_active(&b, t, &c, today()), matches(&b, t, &r, &c, today())) };
        assert_eq!([ms(2026, 11, 2), ms(2026, 11, 3), ms(2026, 11, 17), ms(2026, 11, 18)].map(|d| n(Past7, "14", d).1), [false, true, true, false]);
        assert_eq!([ms(2026, 11, 16), ms(2026, 11, 17), ms(2026, 12, 1), ms(2026, 12, 2)].map(|d| n(Next7, " 14 ", d).1), [false, true, true, false]);
        assert_eq!([ms(2026, 11, 16), ms(2026, 11, 17)].map(|d| n(Past7, "0", d).1), [false, true]);
        for v in [Cond::NO_DAYS, "a", "-3", "99999", "65536", "1.5", "14 天", "１４"] { assert!(!n(Next7, v, today()).0, "{v}"); }
        assert_eq!((n(Past7, "65535", ms(1900, 1, 1)), n(Past7, "007", ms(2026, 11, 10))), ((true, true), (true, true)));
        let at = |date: DateRef, d: i64, now: i64| { let mut r = Record::default(); r.set(DUE, Value::Date(d)); matches(&b, t, &r, &Cond { field: DUE, op: Is, value: String::new(), date }, now) };
        let jan = ms(2027, 1, 15);
        assert!(at(LastMonth, ms(2026, 12, 31), jan) && at(NextMonth, ms(2027, 2, 28), jan) && !at(NextMonth, ms(2027, 3, 1), jan) && at(NextMonth, ms(2027, 1, 1), ms(2026, 12, 5)));
    }

    #[test]
    fn natural_key_and_multi_field_sorting() {
        let words = ["", "a", "A", "a2", "a10", "a02", "a2b", "a 2", "B", "b", "10", "9", "09", "0", "张三", "李四", "x1y2", "x1y10", "é", "E", "a-1", "123456789012345678901234567890", "123456789012345678901234567891", "z"];
        for a in words { for b in words { assert_eq!(natural(a).cmp(&natural(b)), field::text_cmp(a, b), "{a:?} {b:?}"); } }

        let b = base(vec![
            vec![(TEXT, s("b")), (QTY, n(3.)), (STATUS, sel(&[FINISHED]))],
            vec![(TEXT, s("a")), (STATUS, sel(&[TODO]))],
            vec![(TEXT, s("c")), (QTY, n(1.)), (DONE, Value::Bool(true))],
            vec![(TEXT, s("a")), (QTY, n(3.)), (STATUS, sel(&[DOING]))],
            vec![(QTY, n(2.)), (STATUS, sel(&[TODO])), (DONE, Value::Bool(true))],
        ]);
        let t = &b.tables[0];
        let order = |sorts: Vec<SortBy>| run(&b, t, &view(|o| o.sorts = sorts)).records;
        assert_eq!(order(vec![]), [0, 1, 2, 3, 4]);
        assert_eq!((order(vec![asc(QTY)]), order(vec![desc(QTY)])), (vec![2, 4, 0, 3, 1], vec![0, 3, 4, 2, 1]));
        assert_eq!((order(vec![asc(TEXT)]), order(vec![asc(QTY), asc(TEXT)]), order(vec![asc(TEXT), desc(QTY)])), (vec![1, 3, 0, 2, 4], vec![2, 4, 3, 0, 1], vec![3, 1, 0, 2, 4]));
        assert_eq!((order(vec![asc(STATUS)]), order(vec![desc(STATUS), asc(TEXT)]), order(vec![asc(DONE)]), order(vec![asc(999), desc(QTY)])), (vec![1, 4, 3, 0, 2], vec![0, 3, 1, 4, 2], vec![0, 1, 3, 2, 4], vec![0, 3, 4, 2, 1]));
        let b2 = base(vec![vec![(TEXT, s("a10")), (DUE, day(2026, 3, 1)), (LINK, Value::Links(vec![2]))], vec![(TEXT, s("A2")), (DUE, day(2025, 12, 31)), (LINK, Value::Links(vec![1]))], vec![(TEXT, s("a1")), (LINK, Value::Links(vec![3]))]]);
        let t2 = &b2.tables[0];
        let order2 = |sorts: Vec<SortBy>| run(&b2, t2, &view(|o| o.sorts = sorts)).records;
        assert_eq!((order2(vec![asc(TEXT)]), order2(vec![asc(DUE)]), order2(vec![asc(LINK)])), (vec![2, 1, 0], vec![1, 0, 2], vec![0, 2, 1]));
    }

    fn grouped() -> Base {
        base(vec![
            vec![(STATUS, sel(&[DOING])), (QTY, n(1.)), (DONE, Value::Bool(true)), (DUE, Value::Date(field::date_ms(2026, 11, 17, 9, 0)))],
            vec![(STATUS, sel(&[TODO])), (QTY, n(2.)), (DUE, day(2026, 11, 17))],
            vec![(QTY, n(3.))],
            vec![(STATUS, sel(&[DOING])), (QTY, n(4.)), (DONE, Value::Bool(true)), (DUE, day(2026, 11, 18))],
            vec![(STATUS, sel(&[FINISHED])), (QTY, n(5.))],
            vec![(STATUS, sel(&[TODO])), (QTY, n(6.)), (TAGS, sel(&[RED, BLUE]))],
        ])
    }

    #[test]
    fn single_typed_and_nested_grouping() {
        let b = grouped();
        let t = &b.tables[0];
        let r = run(&b, t, &view(|o| o.groups = vec![asc(STATUS)]));
        assert_eq!((brief(&r).as_str(), r.records.as_slice()), ("[待办:2] 1 5 [进行中:2] 0 3 [完成:1] 4 [:1] 2", &[1, 5, 0, 3, 4, 2][..]));
        assert_eq!(r.rows[0], Row::Group(Group { level: 0, field: STATUS, label: "待办".into(), value: sel(&[TODO]), key: "待办".into(), count: 2, folded: false }));
        assert_eq!(brief(&run(&b, t, &view(|o| { o.groups = vec![asc(STATUS)]; o.sorts = vec![desc(QTY)]; }))), "[待办:2] 5 1 [进行中:2] 3 0 [完成:1] 4 [:1] 2");
        assert_eq!(brief(&run(&b, t, &view(|o| { o.groups = vec![asc(STATUS)]; o.folded = ["进行中".to_string(), "∅".to_string()].into(); }))), "[待办:2] 1 5 [进行中:2]- [完成:1] 4 [:1]-");
        assert_eq!(brief(&run(&b, t, &view(|o| o.groups = vec![asc(DONE)]))), "[未勾选:4] 1 2 4 5 [已勾选:2] 0 3");
        assert_eq!(brief(&run(&b, t, &view(|o| o.groups = vec![asc(DUE)]))), "[2026/11/17:2] 0 1 [2026/11/18:1] 3 [:3] 2 4 5");
        assert_eq!(brief(&run(&b, t, &view(|o| o.groups = vec![asc(TAGS)]))), "[红, 蓝:1] 5 [:5] 0 1 2 3 4");

        let nested = run(&b, t, &view(|o| o.groups = vec![asc(STATUS), desc(DONE)]));
        assert_eq!(brief(&nested), "[待办:2] ·[未勾选:2] 1 5 [进行中:2] ·[已勾选:2] 0 3 [完成:1] ·[未勾选:1] 4 [:1] ·[未勾选:1] 2");
        assert_eq!(brief(&run(&b, t, &view(|o| { o.groups = vec![asc(STATUS), desc(DONE)]; o.folded = ["待办".to_string(), "进行中\u{1f}已勾选".to_string()].into(); }))), "[待办:2]- [进行中:2] ·[已勾选:2]- [完成:1] ·[未勾选:1] 4 [:1] ·[未勾选:1] 2");
        let deep = run(&b, t, &view(|o| { o.groups = vec![asc(DONE), asc(STATUS), desc(DUE), asc(QTY)]; o.sorts = vec![desc(QTY)]; }));
        assert_eq!(deep.rows.iter().filter_map(|row| match row { Row::Group(g) => Some(g.level), _ => None }).max(), Some(2));
        let b_num = base(vec![vec![(QTY, n(10.))], vec![(QTY, n(2.))], vec![(QTY, n(10.))], vec![]]);
        assert_eq!(brief(&run(&b_num, &b_num.tables[0], &view(|o| o.groups = vec![asc(QTY)]))), "[2:1] 1 [10:2] 0 2 [:1] 3");
    }

    #[test]
    fn stats_colors_defaults_find_and_blank_table() {
        use FieldType::*;
        let common = [Stat::Count, Stat::Filled, Stat::Empty, Stat::Unique, Stat::PercentFilled, Stat::PercentEmpty];
        assert!(stats_for(Text) == common && stats_for(Number).len() == common.len() + 4 && stats_for(Date).len() == common.len() + 2 && stats_for(Checkbox) == [Stat::Count, Stat::Checked, Stat::Unchecked]);

        let mut b = grouped();
        for (i, p) in [(0, 1000.), (1, 234.5)] { b.tables[0].records[i].set(PRICE, n(p)); }
        for (i, p) in [(0, 0.5), (1, 0.25), (2, 0.255)] { b.tables[0].records[i].set(PROGRESS, n(p)); }
        let t = &b.tables[0];
        let all: Vec<usize> = (0..t.records.len()).collect();
        let of = |f: FieldId, recs: &[usize], s: Stat| stat(&b, t, t.field(f).unwrap(), recs, s);
        assert_eq!((of(STATUS, &all, Stat::Filled), of(STATUS, &all, Stat::Empty), of(STATUS, &all, Stat::Unique), of(STATUS, &all, Stat::PercentFilled), of(STATUS, &[0, 1, 2, 3], Stat::PercentEmpty)), ("5".into(), "1".into(), "3".into(), "83.33%".into(), "25%".into()));
        assert_eq!((of(QTY, &all, Stat::Sum), of(QTY, &all, Stat::Average), of(QTY, &all, Stat::Min), of(QTY, &all, Stat::Max)), ("21".into(), "3.5".into(), "1".into(), "6".into()));
        assert_eq!((of(PRICE, &all, Stat::Sum), of(PRICE, &all, Stat::Average), of(PROGRESS, &all, Stat::Average), of(DUE, &all, Stat::Earliest), of(DUE, &all, Stat::Latest), of(DONE, &all, Stat::Checked)), ("¥1,234.50".into(), "¥617.25".into(), "34%".into(), "2026/11/17".into(), "2026/11/18".into(), "2".into()));
        assert_eq!((of(QTY, &[], Stat::Sum), of(PRICE, &[], Stat::Average), of(DUE, &[2, 4], Stat::Earliest)), ("0".into(), "".into(), "".into()));

        let rule = |conds: Vec<Cond>, color: u8| ColorRule { filter: Filter { all: true, conds }, color };
        let cv = view(|o| o.colors = vec![rule(vec![cond(QTY, Gt, "4")], 3), rule(vec![cond(STATUS, Is, "待办")], 5), rule(vec![], 8)]);
        assert_eq!(t.records.iter().map(|r| row_color(&b, t, r, &cv, today())).collect::<Vec<_>>(), [None, Some(5), None, None, Some(3), Some(3)]);

        let dv = view(|o| o.filter.conds = vec![cond(STATUS, Is, "进行中"), cond(TEXT, Is, "标题"), cond(QTY, Is, "7"), cond(DONE, Is, "true"), cond(DUE, Is, "2026-12-01"), cond(TAGS, Is, "红,绿"), cond(PRICE, Gt, "5"), cond(OWNER, Contains, "李四, 张三")]);
        assert_eq!(defaults_for(t, &dv, None), [(STATUS, sel(&[DOING])), (TEXT, s("标题")), (QTY, n(7.)), (DONE, Value::Bool(true)), (DUE, day(2026, 12, 1)), (TAGS, sel(&[RED, GREEN])), (OWNER, sel(&[LI, ZHANG]))]);
        assert_eq!(defaults_for(t, &view(|o| o.filter = Filter { all: false, conds: vec![cond(STATUS, Is, "进行中"), cond(QTY, Is, "7")] }), None), []);
        let gv = view(|o| { o.groups = vec![asc(STATUS), asc(DONE), asc(DUE)]; o.filter.conds = vec![cond(QTY, Is, "7")]; });
        let gr = run(&b, t, &view(|o| o.groups = gv.opts.groups.clone()));
        let g = gr.rows.iter().find_map(|row| match row { Row::Group(g) if g.key == "进行中\u{1f}已勾选\u{1f}2026/11/18" => Some(g), _ => None }).unwrap();
        assert_eq!(defaults_for(t, &gv, Some(g)), [(QTY, n(7.)), (STATUS, sel(&[DOING])), (DONE, Value::Bool(true)), (DUE, day(2026, 11, 18))]);

        let fb = base(vec![vec![(TEXT, s("Alpha")), (STATUS, sel(&[TODO])), (QTY, n(12.)), (LINK, Value::Links(vec![1]))], vec![(TEXT, s("beta")), (URL, s("https://ALPHA.example")), (PRICE, n(1200.))], vec![(TEXT, s("待办事项")), (DUE, day(2026, 11, 12))]]);
        let ft = &fb.tables[0];
        let fields = [TEXT, STATUS, QTY, PRICE, URL, DUE, LINK, 999];
        assert_eq!((find(&fb, ft, &[0, 1, 2], &fields, "alpha"), find(&fb, ft, &[0, 1, 2], &fields, "1,200"), find(&fb, ft, &[0, 1, 2], &fields, "甲公"), find(&fb, ft, &[0, 1, 2], &fields, "")),
            (vec![(0, TEXT), (1, URL)], vec![(1, PRICE)], vec![(0, LINK)], vec![]));

        let blank = Base::blank(0);
        assert_eq!(run(&blank, &blank.tables[0], &blank.tables[0].views[0]).records, [0, 1, 2, 3, 4]);
        assert_eq!(run(&blank, &Table::default(), &view(|o| o.groups = vec![asc(1)])), ViewResult::default());
    }

    #[test]
    fn kanban_and_calendar_view_projections() {
        let b = grouped();
        let t = &b.tables[0];
        assert_eq!(kanban(&b, t, &view(|o| o.stack = Some(STATUS))), [(None, vec![2]), (Some(TODO), vec![1, 5]), (Some(DOING), vec![0, 3]), (Some(FINISHED), vec![4])]);
        let v = view(|o| { o.stack = Some(STATUS); o.sorts = vec![desc(QTY)]; o.filter.conds = vec![cond(QTY, Lt, "6")]; });
        assert_eq!(kanban(&b, t, &v), [(None, vec![2]), (Some(TODO), vec![1]), (Some(DOING), vec![3, 0]), (Some(FINISHED), vec![4])]);
        assert_eq!(kanban(&b, t, &view(|o| o.stack = Some(999))), [(None, vec![0, 1, 2, 3, 4, 5])]);

        let end_id: FieldId = 23;
        let mut cb = base(vec![
            vec![(TEXT, s("multi")), (DUE, day(2026, 11, 16)), (end_id, day(2026, 11, 25))],
            vec![(TEXT, s("reversed")), (DUE, day(2026, 11, 20)), (end_id, day(2026, 11, 18))],
            vec![(TEXT, s("start_only")), (DUE, day(2026, 11, 17))],
            vec![(TEXT, s("end_only")), (end_id, day(2026, 11, 19))],
            vec![(TEXT, s("none"))],
        ]);
        cb.tables[0].fields.push(fld(end_id, "结束", FieldType::Date, &[]));
        let ct = &cb.tables[0];
        let d = |y, m, dd| ms(y, m, dd).div_euclid(DAY);
        let (spans, unsched) = date_spans(&cb, ct, &view(|o| { o.date = Some(DUE); o.end = Some(end_id); }));
        assert_eq!(unsched, [4]);
        assert_eq!(spans, [
            DateSpan { rec_idx: 0, start_day: d(2026, 11, 16), end_day: d(2026, 11, 25) },
            DateSpan { rec_idx: 1, start_day: d(2026, 11, 20), end_day: d(2026, 11, 20) },
            DateSpan { rec_idx: 2, start_day: d(2026, 11, 17), end_day: d(2026, 11, 17) },
            DateSpan { rec_idx: 3, start_day: d(2026, 11, 19), end_day: d(2026, 11, 19) },
        ]);
        let w1 = d(2026, 11, 16);
        assert_eq!(calendar_week_bars(&spans, w1), [
            CalendarBar { rec_idx: 0, col_start: 0, col_span: 7, lane: 0, starts_here: true, ends_here: false },
            CalendarBar { rec_idx: 2, col_start: 1, col_span: 1, lane: 1, starts_here: true, ends_here: true },
            CalendarBar { rec_idx: 3, col_start: 3, col_span: 1, lane: 1, starts_here: true, ends_here: true },
            CalendarBar { rec_idx: 1, col_start: 4, col_span: 1, lane: 1, starts_here: true, ends_here: true },
        ]);
        assert_eq!(calendar_week_bars(&spans, d(2026, 11, 23)), [CalendarBar { rec_idx: 0, col_start: 0, col_span: 3, lane: 0, starts_here: false, ends_here: true }]);
    }

    #[test]
    #[ignore]
    fn hundred_thousand_rows() {
        use std::time::Instant;
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
        let rows: Vec<Vec<(FieldId, Value)>> = (0..100_000).map(|_| vec![
            (TEXT, s(&format!("Item {} of batch {}", rnd(50_000), rnd(100)))),
            (STATUS, match rnd(4) { 0 => Value::Empty, k => sel(&[TODO + k - 1]) }),
            (QTY, if rnd(20) == 0 { Value::Empty } else { n(rnd(1000) as f64) }),
            (DUE, Value::Date(ms(2026, 1, 1) + rnd(365) as i64 * DAY)),
        ]).collect();
        let b = base(rows);
        let t = &b.tables[0];
        let time = |name: &str, v: &View| {
            let mut best = f64::MAX;
            let mut r = ViewResult::default();
            for _ in 0..5 { let at = Instant::now(); r = run(&b, t, v); best = best.min(at.elapsed().as_secs_f64() * 1000.); }
            println!("{name}: {best:.1} ms ({} of {} records, {} rows)", r.records.len(), t.records.len(), r.rows.len());
            best
        };
        let filter = Filter { all: true, conds: vec![cond(QTY, Gt, "100"), cond(TEXT, Contains, "item 1")] };
        time("no filter, no sort", &view(|_| {}));
        time("filter (number + text)", &view(|o| o.filter = filter.clone()));
        time("2 sorts (select, text), no filter", &view(|o| o.sorts = vec![asc(STATUS), desc(TEXT)]));
        time("2 sorts (number, date), no filter", &view(|o| o.sorts = vec![desc(QTY), asc(DUE)]));
        time("2 groups + sort, no filter", &view(|o| { o.groups = vec![asc(STATUS), desc(DUE)]; o.sorts = vec![asc(TEXT)]; }));
        let ms = time("filter + 2 sorts (select, text)", &view(|o| { o.filter = filter.clone(); o.sorts = vec![asc(STATUS), desc(TEXT)]; }));
        assert!(cfg!(debug_assertions) || ms < 100., "{ms:.1} ms");
    }
}
