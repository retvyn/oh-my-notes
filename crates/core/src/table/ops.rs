use super::field;
use super::model::*;
use rustc_hash::{FxHashMap, FxHashSet};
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

impl Op {
    pub fn is_view_only(&self) -> bool {
        matches!(self, Op::InsertView { .. } | Op::RemoveView(_) | Op::SetView(_) | Op::MoveView { .. })
    }
}

impl BaseOp {
    pub fn is_view_only(&self) -> bool {
        matches!(self, BaseOp::Table(_, op) if op.is_view_only())
    }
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
                let mut old = Vec::with_capacity(cells.len());
                let mut stamps: Vec<(RecId, i64, Option<String>)> = vec![];
                if cells.len() <= 8 {
                    for (rid, fid, v) in cells {
                        let Some(r) = self.records.iter_mut().find(|r| r.id == rid) else { continue };
                        let v = v.normal();
                        if *r.get(fid) == v { continue; }
                        old.push((rid, fid, r.get(fid).clone()));
                        r.set(fid, v);
                        if !stamps.iter().any(|(id, ..)| *id == rid) { stamps.push((rid, r.modified, r.updated_by.clone())); }
                        r.modified = now;
                        r.updated_by = Some(writer.to_string());
                        dirty.row(tid, rid);
                    }
                } else {
                    let mut index = FxHashMap::with_capacity_and_hasher(self.records.len(), Default::default());
                    for (i, r) in self.records.iter().enumerate() { index.insert(r.id, i); }
                    let mut stamped = FxHashSet::default();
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
                }
                if old.is_empty() { return vec![]; }
                old.reverse();
                vec![Op::SetCells(old), Op::Stamp(stamps)]
            }
            Op::SetBodies(bodies) => {
                let now = field::now();
                let mut old = Vec::with_capacity(bodies.len());
                let mut stamps: Vec<(RecId, i64, Option<String>)> = vec![];
                if bodies.len() <= 8 {
                    for (rid, raw, updated) in bodies {
                        let Some(r) = self.records.iter_mut().find(|r| r.id == rid) else { continue };
                        let norm = raw.and_then(|b| normalize_body(&b));
                        if r.body == norm && (norm.is_none() || updated.is_none() || r.body_updated == updated) { continue; }
                        let next_updated = norm.as_ref().map(|_| updated.unwrap_or(now));
                        old.push((rid, std::mem::replace(&mut r.body, norm), std::mem::replace(&mut r.body_updated, next_updated)));
                        if !stamps.iter().any(|(id, ..)| *id == rid) { stamps.push((rid, r.modified, r.updated_by.clone())); }
                        r.modified = now;
                        r.updated_by = Some(writer.to_string());
                        dirty.body(tid, rid);
                        dirty.row(tid, rid);
                    }
                } else {
                    let mut index = FxHashMap::with_capacity_and_hasher(self.records.len(), Default::default());
                    for (i, r) in self.records.iter().enumerate() { index.insert(r.id, i); }
                    let mut stamped = FxHashSet::default();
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
                    dirty.body(tid, r.id);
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
            Some(last) => {
                let coalesce_view = matches!(
                    (undo.as_slice(), last.first()),
                    ([BaseOp::Table(t1, Op::SetView(v1))], Some(BaseOp::Table(t2, Op::SetView(v2)))) if t1 == t2 && v1.id == v2.id
                );
                if !coalesce_view {
                    let mut u = undo;
                    u.append(last);
                    *last = u;
                }
            }
            None => self.undo.push(undo),
        }
        self.redo.clear();
        true
    }

    fn apply_all(&mut self, ops: Vec<BaseOp>) -> Vec<BaseOp> {
        let view_only = ops.iter().all(BaseOp::is_view_only);
        let mut undo = vec![];
        for op in ops {
            let mut inv = self.base.apply(op, &mut self.dirty);
            inv.append(&mut undo);
            undo = inv;
        }
        if !undo.is_empty() {
            if !view_only {
                super::calc::recalc(&mut self.base, &mut self.dirty);
            }
            self.rev += 1;
        }
        undo
    }

    #[cfg(any(test, debug_assertions))]
    pub fn check_invariants(&self) {
        let mut rec_indices: FxHashMap<TableId, FxHashMap<RecId, usize>> = FxHashMap::with_capacity_and_hasher(self.base.tables.len(), Default::default());
        for t in &self.base.tables {
            let mut seen = FxHashMap::with_capacity_and_hasher(t.records.len(), Default::default());
            for (idx, r) in t.records.iter().enumerate() {
                assert!(seen.insert(r.id, idx).is_none(), "duplicate record id {} in table {}", r.id, t.id);
            }
            rec_indices.insert(t.id, seen);
        }
        for t in &self.base.tables {
            for f in &t.fields {
                if f.ty != FieldType::Link { continue; }
                let reciprocal = f.opts.link_table.zip(f.opts.back).and_then(|(ot_id, bf_id)| {
                    let ot = self.base.table(ot_id)?;
                    let bf = ot.field(bf_id).filter(|bf| bf.ty == FieldType::Link)?;
                    Some((ot, bf.id))
                });
                for r in &t.records {
                    let Value::Links(targets) = r.get(f.id) else { continue };
                    if f.opts.single {
                        assert!(
                            targets.len() <= 1,
                            "single link field {} in table {} record {} has {} targets",
                            f.id, t.id, r.id, targets.len()
                        );
                    }
                    if let Some((ot, bf_id)) = reciprocal {
                        let ot_idx = &rec_indices[&ot.id];
                        for &target_id in targets {
                            let Some(&idx) = ot_idx.get(&target_id) else {
                                panic!("dangling link from table {} record {} field {} to missing record {} in table {}", t.id, r.id, f.id, target_id, ot.id);
                            };
                            let has_back = matches!(ot.records[idx].get(bf_id), Value::Links(back_ids) if back_ids.contains(&r.id));
                            assert!(
                                has_back,
                                "asymmetric link: table {} record {} field {} -> table {} record {} missing back-link on field {}",
                                t.id, r.id, f.id, ot.id, target_id, bf_id
                            );
                        }
                    }
                }
            }
        }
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

    #[test]
    fn insert_records_always_marks_dirty_body_for_z8_non_resurrection() {
        let mut d = Doc::new(Base::blank_seeded(0, 11));
        let tid = d.base.tables[0].id;
        let r1 = d.base.tables[0].records[0].id;
        assert!(d.set_record_body(tid, r1, Some("<title></title><p>hello</p>")));
        d.dirty = Dirty::default();
        assert!(d.set_record_body(tid, r1, None));
        assert!(d.remove_records(tid, &[r1]));
        assert!(d.dirty.bodies.get(&tid).is_none_or(|b| !b.contains(&r1)));
        assert!(d.undo());
        assert!(d.dirty.bodies.get(&tid).is_some_and(|b| b.contains(&r1)));
        assert!(d.dirty.removed.get(&tid).is_none_or(|rm| !rm.contains(&r1)));
    }

    #[test]
    fn view_only_ops_skip_recalc_and_coalesce_joined_set_view() {
        let mut d = Doc::new(Base::blank_seeded(0, 13));
        let tid = d.base.tables[0].id;
        let fid = d.base.tables[0].fields[0].id;
        let vid = d.base.tables[0].views[0].id;
        let r0 = d.base.tables[0].records[0].id;
        let f_auto = d.add_field(tid, None, "编号", FieldType::AutoNumber, FieldOpts::default()).unwrap();
        d.dirty = Dirty::default();
        d.base.table_mut(tid).unwrap().record_mut(r0).unwrap().cells.remove(&f_auto);
        let rev0 = d.rev;
        assert!(d.edit_view_joined(tid, vid, |v| { v.opts.widths.insert(fid, 150.0); }));
        assert!(d.edit_view_joined(tid, vid, |v| { v.opts.widths.insert(fid, 180.0); }));
        assert!(d.edit_view_joined(tid, vid, |v| { v.opts.widths.insert(fid, 210.0); }));
        assert_eq!(d.rev, rev0 + 3);
        assert!(d.base.table(tid).unwrap().record(r0).unwrap().get(f_auto).is_empty());
        assert!(d.dirty.meta && d.dirty.rows.is_empty());
        assert!(d.undo());
        assert_eq!(d.base.table(tid).unwrap().view(vid).unwrap().opts.widths.get(&fid), None);
        assert!(d.redo());
        assert_eq!(d.base.table(tid).unwrap().view(vid).unwrap().opts.widths.get(&fid), Some(&210.0));
    }

    #[test]
    fn check_invariants_detects_dup_id_asymmetry_and_single_overflow() {
        let mut d = Doc::new(Base::blank_seeded(0, 15));
        let t1 = d.base.tables[0].id;
        let t2 = d.add_table("T2");
        let l1 = d.add_field(t1, None, "L", FieldType::Link, FieldOpts { link_table: Some(t2), back: Some(0), single: true, ..Default::default() }).unwrap();
        let r1 = d.base.table(t1).unwrap().records[0].id;
        let r2a = d.base.table(t2).unwrap().records[0].id;
        let r2b = d.base.table(t2).unwrap().records[1].id;
        assert!(d.set_cells(t1, vec![(r1, l1, Value::Links(vec![r2a]))]));
        d.check_invariants();

        let mut dup_doc = d.clone();
        let clone_r = dup_doc.base.table(t1).unwrap().records[0].clone();
        dup_doc.base.table_mut(t1).unwrap().records.push(clone_r);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dup_doc.check_invariants())).is_err());

        let mut asym_doc = d.clone();
        let back = asym_doc.base.table(t1).unwrap().field(l1).unwrap().opts.back.unwrap();
        asym_doc.base.table_mut(t2).unwrap().record_mut(r2a).unwrap().cells.remove(&back);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| asym_doc.check_invariants())).is_err());

        let mut single_doc = d.clone();
        single_doc.base.table_mut(t1).unwrap().record_mut(r1).unwrap().set(l1, Value::Links(vec![r2a, r2b]));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| single_doc.check_invariants())).is_err());
    }
}
