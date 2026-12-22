use super::field;
use super::model::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    SetCells(Vec<(RecId, FieldId, Value)>),
    SetBodies(Vec<(RecId, Option<String>, Option<i64>)>),
    Stamp(Vec<(RecId, i64, Option<String>)>),
    InsertRecords(Vec<(usize, Record)>),
    RemoveRecords(Vec<RecId>),
    Move(Vec<(RecId, String)>),
    InsertField { at: usize, field: Field, cells: Vec<(RecId, Value)> },
    RemoveField(FieldId),
    SetField { field: Field, cells: Option<Vec<(RecId, Value)>> },
    MoveField { id: FieldId, to: usize },
    InsertView { at: usize, view: View },
    RemoveView(ViewId),
    SetView(View),
    MoveView { id: ViewId, to: usize },
    Rename(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BaseOp {
    Table(TableId, Op),
    InsertTable { at: usize, table: Box<Table> },
    RemoveTable(TableId),
    MoveTable { id: TableId, to: usize },
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Dirty {
    pub schema: HashSet<TableId>,
    pub rows: HashMap<TableId, HashSet<RecId>>,
    pub removed: HashMap<TableId, HashSet<RecId>>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub bodies: HashMap<TableId, HashSet<RecId>>,
    pub meta: bool,
    pub dropped: Vec<String>,
}

impl Dirty {
    pub fn is_clean(&self) -> bool { *self == Dirty::default() }
    pub fn row(&mut self, t: TableId, r: RecId) { self.rows.entry(t).or_default().insert(r); }
    pub fn body(&mut self, t: TableId, r: RecId) { self.bodies.entry(t).or_default().insert(r); }
}

impl Base {
    pub fn apply(&mut self, op: BaseOp, dirty: &mut Dirty) -> Vec<BaseOp> {
        match op {
            BaseOp::Table(tid, op) => {
                let Base { tables, writer, .. } = self;
                let Some(t) = tables.iter_mut().find(|t| t.id == tid) else { return vec![] };
                t.apply(op, &writer.0, dirty).into_iter().map(|o| BaseOp::Table(tid, o)).collect()
            }
            BaseOp::InsertTable { at, table } => {
                let id = table.id;
                if self.table(id).is_some() { return vec![]; }
                for r in &table.records {
                    if r.has_body() { dirty.body(id, r.id); }
                }
                self.tables.insert(at.min(self.tables.len()), *table);
                dirty.schema.insert(id);
                dirty.meta = true;
                vec![BaseOp::RemoveTable(id)]
            }
            BaseOp::RemoveTable(id) => {
                let Some(at) = self.tables.iter().position(|t| t.id == id) else { return vec![] };
                let table = self.tables.remove(at);
                dirty.dropped.push(table.name.clone());
                dirty.schema.remove(&id);
                dirty.rows.remove(&id);
                dirty.removed.remove(&id);
                dirty.bodies.remove(&id);
                dirty.meta = true;
                vec![BaseOp::InsertTable { at, table: Box::new(table) }]
            }
            BaseOp::MoveTable { id, to } => {
                let Some(from) = self.tables.iter().position(|t| t.id == id) else { return vec![] };
                let t = self.tables.remove(from);
                self.tables.insert(to.min(self.tables.len()), t);
                dirty.meta = true;
                vec![BaseOp::MoveTable { id, to: from }]
            }
        }
    }
}

impl Table {
    pub fn apply(&mut self, op: Op, writer: &str, dirty: &mut Dirty) -> Vec<Op> {
        let tid = self.id;
        match op {
            Op::SetCells(cells) => {
                let now = field::now();
                let index: HashMap<RecId, usize> = self.records.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
                let mut old = Vec::with_capacity(cells.len());
                let mut stamps = vec![];
                let mut stamped = HashSet::new();
                for (rid, fid, v) in cells {
                    let Some(&i) = index.get(&rid) else { continue };
                    let r = &mut self.records[i];
                    let v = v.normal();
                    if *r.get(fid) == v { continue; }
                    old.push((rid, fid, r.get(fid).clone()));
                    r.set(fid, v);
                    if stamped.insert(rid) { stamps.push((rid, r.modified, r.updated_by.clone())); }
                    r.modified = now;
                    r.updated_by = Some(writer.to_string());
                    dirty.row(tid, rid);
                }
                if old.is_empty() { return vec![]; }
                old.reverse();
                vec![Op::SetCells(old), Op::Stamp(stamps)]
            }
            Op::SetBodies(bodies) => {
                let now = field::now();
                let index: HashMap<RecId, usize> = self.records.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
                let mut old = Vec::with_capacity(bodies.len());
                let mut stamps = vec![];
                let mut stamped = HashSet::new();
                for (rid, raw, updated) in bodies {
                    let Some(&i) = index.get(&rid) else { continue };
                    let r = &mut self.records[i];
                    let norm = raw.and_then(|b| normalize_body(&b));
                    if r.body == norm && (norm.is_none() || updated.is_none() || r.body_updated == updated) { continue; }
                    let next_updated = norm.as_ref().map(|_| updated.unwrap_or(now));
                    old.push((rid, std::mem::replace(&mut r.body, norm), std::mem::replace(&mut r.body_updated, next_updated)));
                    if stamped.insert(rid) { stamps.push((rid, r.modified, r.updated_by.clone())); }
                    r.modified = now;
                    r.updated_by = Some(writer.to_string());
                    dirty.body(tid, rid);
                    dirty.row(tid, rid);
                }
                if old.is_empty() { return vec![]; }
                old.reverse();
                vec![Op::SetBodies(old), Op::Stamp(stamps)]
            }
            Op::Stamp(stamps) => {
                let mut old = vec![];
                for (rid, at, by) in stamps {
                    let Some(r) = self.record_mut(rid) else { continue };
                    if r.modified == at && r.updated_by == by { continue; }
                    old.push((rid, std::mem::replace(&mut r.modified, at), std::mem::replace(&mut r.updated_by, by)));
                    dirty.row(tid, rid);
                }
                if old.is_empty() { return vec![]; }
                vec![Op::Stamp(old)]
            }
            Op::InsertRecords(recs) => {
                let mut ids = vec![];
                for (at, r) in recs {
                    if self.record(r.id).is_some() { continue; }
                    self.next_auto = self.next_auto.max(r.auto + 1);
                    ids.push(r.id);
                    dirty.row(tid, r.id);
                    if r.has_body() { dirty.body(tid, r.id); }
                    if let Some(gone) = dirty.removed.get_mut(&tid) { gone.remove(&r.id); }
                    self.records.insert(at.min(self.records.len()), r);
                }
                if ids.is_empty() { return vec![]; }
                for id in super::order::repair(&mut self.records) { dirty.row(tid, id); }
                vec![Op::RemoveRecords(ids)]
            }
            Op::RemoveRecords(ids) => {
                let ids: HashSet<RecId> = ids.into_iter().collect();
                let mut gone = vec![];
                let mut i = 0;
                let mut row = 0;
                while i < self.records.len() {
                    if ids.contains(&self.records[i].id) {
                        let r = self.records.remove(i);
                        if let Some(rows) = dirty.rows.get_mut(&tid) { rows.remove(&r.id); }
                        if let Some(bodies) = dirty.bodies.get_mut(&tid) { bodies.remove(&r.id); }
                        dirty.removed.entry(tid).or_default().insert(r.id);
                        gone.push((row, r));
                    } else { i += 1; }
                    row += 1;
                }
                if gone.is_empty() { return vec![]; }
                vec![Op::InsertRecords(gone)]
            }
            Op::Move(keys) => {
                let mut old = vec![];
                let mut moving = vec![];
                for (id, ord) in keys {
                    let Some(i) = self.index_of(id).filter(|i| self.records[*i].ord != ord) else { continue };
                    let mut r = self.records.remove(i);
                    old.push((id, std::mem::replace(&mut r.ord, ord)));
                    moving.push(r);
                }
                if moving.is_empty() { return vec![]; }
                for r in moving {
                    dirty.row(tid, r.id);
                    let at = self.records.partition_point(|x| (x.ord.as_str(), x.id) < (r.ord.as_str(), r.id));
                    self.records.insert(at, r);
                }
                vec![Op::Move(old)]
            }
            Op::InsertField { at, field, cells } => {
                if self.field(field.id).is_some() { return vec![]; }
                let id = field.id;
                self.fields.insert(at.clamp(if self.fields.is_empty() { 0 } else { 1 }, self.fields.len()), field);
                let index: HashMap<RecId, usize> = self.records.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
                for (rid, v) in cells { if let Some(&i) = index.get(&rid) { self.records[i].set(id, v); } }
                dirty.schema.insert(tid);
                vec![Op::RemoveField(id)]
            }
            Op::RemoveField(id) => {
                let Some(at) = self.fields.iter().position(|f| f.id == id).filter(|at| *at > 0) else { return vec![] };
                let field = self.fields.remove(at);
                let cells: Vec<(RecId, Value)> = self.records.iter_mut().filter_map(|r| r.cells.remove(&id).map(|v| (r.id, v))).collect();
                let mut undo = vec![Op::InsertField { at, field, cells }];
                for v in &mut self.views {
                    let before = v.clone();
                    forget_field(&mut v.opts, id);
                    if *v != before { undo.push(Op::SetView(before)); dirty.meta = true; }
                }
                dirty.schema.insert(tid);
                undo
            }
            Op::SetField { field, cells } => {
                let Some(at) = self.fields.iter().position(|f| f.id == field.id) else { return vec![] };
                let id = field.id;
                let mark_only = cells.is_none() && FieldOpts { unique: field.opts.unique, ..self.fields[at].opts.clone() } == field.opts && Field { opts: field.opts.clone(), ..self.fields[at].clone() } == field;
                let old = std::mem::replace(&mut self.fields[at], field);
                if mark_only { dirty.meta = true; return vec![Op::SetField { field: old, cells: None }]; }
                let old_cells = cells.map(|cells| {
                    let before: Vec<(RecId, Value)> = self.records.iter_mut().filter_map(|r| r.cells.remove(&id).map(|v| (r.id, v))).collect();
                    let index: HashMap<RecId, usize> = self.records.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
                    for (rid, v) in cells { if let Some(&i) = index.get(&rid) { self.records[i].set(id, v); } }
                    before
                });
                dirty.schema.insert(tid);
                vec![Op::SetField { field: old, cells: old_cells }]
            }
            Op::MoveField { id, to } => {
                let Some(from) = self.fields.iter().position(|f| f.id == id).filter(|at| *at > 0) else { return vec![] };
                let to = to.clamp(1, self.fields.len() - 1);
                if from == to { return vec![]; }
                let f = self.fields.remove(from);
                self.fields.insert(to, f);
                dirty.schema.insert(tid);
                vec![Op::MoveField { id, to: from }]
            }
            Op::InsertView { at, view } => {
                if self.view(view.id).is_some() { return vec![]; }
                let id = view.id;
                self.views.insert(at.min(self.views.len()), view);
                dirty.meta = true;
                vec![Op::RemoveView(id)]
            }
            Op::RemoveView(id) => {
                if self.views.len() <= 1 { return vec![]; }
                let Some(at) = self.views.iter().position(|v| v.id == id) else { return vec![] };
                let view = self.views.remove(at);
                dirty.meta = true;
                vec![Op::InsertView { at, view }]
            }
            Op::SetView(view) => {
                let Some(v) = self.view_mut(view.id) else { return vec![] };
                if *v == view { return vec![]; }
                let old = std::mem::replace(v, view);
                dirty.meta = true;
                vec![Op::SetView(old)]
            }
            Op::MoveView { id, to } => {
                let Some(from) = self.views.iter().position(|v| v.id == id) else { return vec![] };
                let to = to.min(self.views.len() - 1);
                if from == to { return vec![]; }
                let v = self.views.remove(from);
                self.views.insert(to, v);
                dirty.meta = true;
                vec![Op::MoveView { id, to: from }]
            }
            Op::Rename(name) => {
                if name == self.name { return vec![]; }
                let old = std::mem::replace(&mut self.name, name);
                dirty.dropped.push(old.clone());
                dirty.schema.insert(tid);
                dirty.meta = true;
                vec![Op::Rename(old)]
            }
        }
    }
}

pub fn rename_fields(o: &mut ViewOpts, to: &HashMap<FieldId, FieldId>) {
    if to.is_empty() { return; }
    let m = |f: &mut FieldId| if let Some(n) = to.get(f) { *f = *n; };
    o.order.iter_mut().for_each(m);
    o.hidden = o.hidden.drain().map(|mut f| { m(&mut f); f }).collect();
    o.nowrap = o.nowrap.drain().map(|mut f| { m(&mut f); f }).collect();
    o.required = o.required.drain().map(|mut f| { m(&mut f); f }).collect();
    o.widths = std::mem::take(&mut o.widths).into_iter().map(|(mut f, w)| { m(&mut f); (f, w) }).collect();
    o.stats = std::mem::take(&mut o.stats).into_iter().map(|(mut f, s)| { m(&mut f); (f, s) }).collect();
    o.filter.conds.iter_mut().for_each(|c| m(&mut c.field));
    o.sorts.iter_mut().chain(o.groups.iter_mut()).for_each(|s| m(&mut s.field));
    for rule in &mut o.colors { rule.filter.conds.iter_mut().for_each(|c| m(&mut c.field)); }
    for f in [&mut o.stack, &mut o.cover, &mut o.date, &mut o.end].into_iter().flatten() { m(f); }
}

fn forget_field(o: &mut ViewOpts, id: FieldId) {
    o.order.retain(|f| *f != id);
    o.hidden.remove(&id);
    o.nowrap.remove(&id);
    o.required.remove(&id);
    o.widths.remove(&id);
    o.filter.conds.retain(|c| c.field != id);
    o.sorts.retain(|s| s.field != id);
    o.groups.retain(|s| s.field != id);
    o.stats.remove(&id);
    for rule in &mut o.colors { rule.filter.conds.retain(|c| c.field != id); }
    o.colors.retain(|r| !r.filter.conds.is_empty());
    for slot in [&mut o.stack, &mut o.cover, &mut o.date, &mut o.end] { if *slot == Some(id) { *slot = None; } }
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub base: Base,
    pub dirty: Dirty,
    undo: Vec<Vec<BaseOp>>,
    redo: Vec<Vec<BaseOp>>,
    pub rev: u64,
}

const UNDO_DEPTH: usize = 200;

impl Doc {
    pub fn new(base: Base) -> Doc {
        let mut d = Doc { base, ..Default::default() };
        let mut dirty = Dirty::default();
        super::calc::recalc(&mut d.base, &mut dirty);
        d
    }

    pub fn run(&mut self, ops: Vec<BaseOp>) -> bool {
        let undo = self.apply_all(ops);
        if undo.is_empty() { return false; }
        self.undo.push(undo);
        if self.undo.len() > UNDO_DEPTH { self.undo.remove(0); }
        self.redo.clear();
        true
    }

    pub fn run_in(&mut self, table: TableId, ops: Vec<Op>) -> bool { self.run(ops.into_iter().map(|o| BaseOp::Table(table, o)).collect()) }

    pub fn run_joined(&mut self, ops: Vec<BaseOp>) -> bool {
        let undo = self.apply_all(ops);
        if undo.is_empty() { return false; }
        match self.undo.last_mut() {
            Some(last) => { let mut u = undo; u.append(last); *last = u; }
            None => self.undo.push(undo),
        }
        self.redo.clear();
        true
    }

    fn apply_all(&mut self, ops: Vec<BaseOp>) -> Vec<BaseOp> {
        let mut undo = vec![];
        for op in ops {
            let mut inv = self.base.apply(op, &mut self.dirty);
            inv.append(&mut undo);
            undo = inv;
        }
        if !undo.is_empty() {
            super::calc::recalc(&mut self.base, &mut self.dirty);
            self.rev += 1;
        }
        undo
    }

    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }

    pub fn undo(&mut self) -> bool {
        let Some(ops) = self.undo.pop() else { return false };
        let inv = self.apply_all(ops);
        if !inv.is_empty() { self.redo.push(inv); }
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(ops) = self.redo.pop() else { return false };
        let inv = self.apply_all(ops);
        if !inv.is_empty() { self.undo.push(inv); }
        true
    }

    pub fn replace(&mut self, base: Base) {
        *self = Doc { rev: self.rev + 1, ..Doc::new(base) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_and_forget_cover_required() {
        let mut o = ViewOpts {
            required: [10, 20].into_iter().collect(),
            stack: Some(10),
            date: Some(20),
            end: Some(30),
            ..Default::default()
        };
        rename_fields(&mut o, &HashMap::from([(10, 100), (20, 200)]));
        assert_eq!(o.required, [100, 200].into_iter().collect());
        assert_eq!((o.stack, o.date, o.end), (Some(100), Some(200), Some(30)));
        forget_field(&mut o, 100);
        assert_eq!(o.required, [200].into_iter().collect());
        assert_eq!(o.stack, None);
    }
}
