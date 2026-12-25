use super::field;
use super::formula;
use super::model::*;
use super::ops::{BaseOp, Doc, Op};
use std::collections::{BTreeMap, HashMap, HashSet};

struct LinkSync<'a> {
    base: &'a Base,
    new_tid: TableId,
    new_recs: &'a mut [(usize, Record)],
    new_map: HashMap<RecId, usize>,
    edits: BTreeMap<(TableId, RecId, FieldId), Vec<RecId>>,
}

impl<'a> LinkSync<'a> {
    fn new(base: &'a Base, new_tid: TableId, new_recs: &'a mut [(usize, Record)]) -> Self {
        let new_map = new_recs.iter().enumerate().map(|(i, (_, r))| (r.id, i)).collect();
        LinkSync { base, new_tid, new_recs, new_map, edits: BTreeMap::new() }
    }

    fn get_links(&self, tid: TableId, rid: RecId, fid: FieldId) -> Vec<RecId> {
        if tid == self.new_tid && let Some(&idx) = self.new_map.get(&rid) {
            return match self.new_recs[idx].1.get(fid) { Value::Links(l) => l.clone(), _ => vec![] };
        }
        if let Some(l) = self.edits.get(&(tid, rid, fid)) {
            return l.clone();
        }
        self.base.table(tid).and_then(|t| t.record(rid)).map(|r| match r.get(fid) {
            Value::Links(l) => l.clone(),
            _ => vec![],
        }).unwrap_or_default()
    }

    fn set_links(&mut self, tid: TableId, rid: RecId, fid: FieldId, ids: Vec<RecId>) {
        if tid == self.new_tid && let Some(&idx) = self.new_map.get(&rid) {
            self.new_recs[idx].1.set(fid, Value::Links(ids).normal());
        } else {
            self.edits.insert((tid, rid, fid), ids);
        }
    }

    fn sanitize(&self, f: &Field, raw: Vec<RecId>) -> Vec<RecId> {
        let mut targets = match Value::Links(raw).normal() { Value::Links(l) => l, _ => vec![] };
        if let Some(ot_id) = f.opts.link_table && let Some(ot) = self.base.table(ot_id) {
            targets.retain(|&dst| ot.record(dst).is_some() || (ot_id == self.new_tid && self.new_map.contains_key(&dst)));
        }
        if f.opts.single && targets.len() > 1 {
            targets = vec![targets[targets.len() - 1]];
        }
        targets
    }

    fn write(&mut self, src_t: TableId, src_r: RecId, src_f: FieldId, raw: Vec<RecId>, is_new: bool) {
        let Some(f) = self.base.table(src_t).and_then(|t| t.field(src_f)).filter(|f| f.ty == FieldType::Link) else { return };
        let targets = self.sanitize(f, raw);
        let old = self.get_links(src_t, src_r, src_f);
        if !is_new && old == targets { return; }
        self.set_links(src_t, src_r, src_f, targets.clone());
        let (Some(other_t), Some(back_f)) = (f.opts.link_table, f.opts.back) else { return };
        let Some(bf) = self.base.table(other_t).and_then(|ot| ot.field(back_f)).filter(|bf| bf.ty == FieldType::Link) else { return };
        let back_single = bf.opts.single;
        for &dst in &old {
            if !targets.contains(&dst) {
                let mut bl = self.get_links(other_t, dst, back_f);
                bl.retain(|&id| id != src_r);
                self.set_links(other_t, dst, back_f, bl);
            }
        }
        for &dst in &targets {
            let mut bl = self.get_links(other_t, dst, back_f);
            if back_single {
                for &old_peer in &bl {
                    if old_peer != src_r {
                        let mut pl = self.get_links(src_t, old_peer, src_f);
                        pl.retain(|&id| id != dst);
                        self.set_links(src_t, old_peer, src_f, pl);
                    }
                }
                self.set_links(other_t, dst, back_f, vec![src_r]);
            } else if !bl.contains(&src_r) {
                bl.push(src_r);
                self.set_links(other_t, dst, back_f, bl);
            }
        }
    }

    fn into_ops(self, tid: TableId, mut tid_cells: Vec<(RecId, FieldId, Value)>) -> Vec<BaseOp> {
        let mut by_table: BTreeMap<TableId, Vec<(RecId, FieldId, Value)>> = BTreeMap::new();
        for ((t, r, f), ids) in self.edits {
            let v = Value::Links(ids).normal();
            let same = self.base.table(t).and_then(|tb| tb.record(r)).is_some_and(|rec| *rec.get(f) == v);
            if same { continue; }
            if t == tid {
                tid_cells.push((r, f, v));
            } else {
                by_table.entry(t).or_default().push((r, f, v));
            }
        }
        let mut ops = vec![];
        if !tid_cells.is_empty() {
            ops.push(BaseOp::Table(tid, Op::SetCells(tid_cells)));
        }
        for (other, cells) in by_table {
            if !cells.is_empty() {
                ops.push(BaseOp::Table(other, Op::SetCells(cells)));
            }
        }
        ops
    }
}

fn back_is_single(base: &Base, f: &Field) -> bool {
    let (Some(other), Some(back)) = (f.opts.link_table, f.opts.back) else { return false };
    base.table(other).and_then(|ot| ot.field(back)).is_some_and(|bf| bf.ty == FieldType::Link && bf.opts.single)
}

impl Doc {
    pub fn table(&self, t: TableId) -> Option<&Table> { self.base.table(t) }

    fn blank_record(&self, t: &Table, id: RecId, n: u64) -> Record {
        let now = field::now();
        let by = Some(self.base.writer.0.clone());
        let mut r = Record { id, created: now, modified: now, created_by: by.clone(), updated_by: by, auto: t.next_auto + n, ..Default::default() };
        for f in t.fields.iter().filter(|f| !f.ty.computed() && !f.opts.default.is_empty()) {
            let v = if f.ty.is_date() && f.opts.default == "now" { Value::Date(if f.opts.time { now - now.rem_euclid(60_000) } else { field::today() }) } else { field::parse(f, &f.opts.default) };
            r.set(f.id, v);
        }
        r
    }

    pub fn add_records(&mut self, tid: TableId, at: Option<usize>, n: usize, with: &[(FieldId, Value)]) -> Vec<RecId> {
        let new = self.base.new_rec_ids(tid, n);
        let Some(t) = self.base.table(tid) else { return vec![] };
        let at = at.unwrap_or(t.records.len()).min(t.records.len());
        let mut pending_links: Vec<(RecId, FieldId, Vec<RecId>)> = vec![];
        let mut recs: Vec<(usize, Record)> = (0..n).map(|i| {
            let mut r = self.blank_record(t, new[i], i as u64);
            for (f, v) in with {
                if t.field(*f).is_some_and(|f| !f.ty.computed()) {
                    r.set(*f, v.clone());
                }
            }
            for f in t.fields.iter().filter(|f| f.ty == FieldType::Link) {
                if let Some(v) = r.cells.remove(&f.id) {
                    let raw = match v { Value::Links(l) => l, _ => vec![] };
                    if !raw.is_empty() {
                        pending_links.push((r.id, f.id, raw));
                    }
                }
            }
            (at + i, r)
        }).collect();
        let ids: Vec<RecId> = recs.iter().map(|r| r.1.id).collect();
        let extra_ops = {
            let mut sync = LinkSync::new(&self.base, tid, &mut recs);
            for (rid, fid, raw) in pending_links {
                sync.write(tid, rid, fid, raw, true);
            }
            sync.into_ops(tid, vec![])
        };
        let mut ops = vec![BaseOp::Table(tid, Op::InsertRecords(recs))];
        ops.extend(extra_ops);
        self.run(ops);
        ids
    }

    pub fn duplicate_records(&mut self, tid: TableId, ids: &[RecId]) -> Vec<RecId> {
        let count = self.base.table(tid).map_or(0, |t| t.records.iter().filter(|r| ids.contains(&r.id)).count());
        let new = self.base.new_rec_ids(tid, count);
        let Some(t) = self.base.table(tid) else { return vec![] };
        let mut recs = vec![];
        let mut pending_links: Vec<(RecId, FieldId, Vec<RecId>)> = vec![];
        let mut n = 0;
        for (i, r) in t.records.iter().enumerate().filter(|(_, r)| ids.contains(&r.id)) {
            let mut c = self.blank_record(t, new[n as usize], n);
            c.cells.clear();
            for f in &t.fields {
                if !f.ty.copies() { continue; }
                let Some(v) = r.cells.get(&f.id) else { continue };
                if f.ty == FieldType::Link {
                    if back_is_single(&self.base, f) { continue; }
                    if let Value::Links(l) = v && !l.is_empty() {
                        pending_links.push((c.id, f.id, l.clone()));
                    }
                } else {
                    c.cells.insert(f.id, v.clone());
                }
            }
            if let Some(b) = r.body_text() {
                c.body = Some(b.to_string());
                c.body_updated = Some(c.modified);
            }
            n += 1;
            recs.push((i + n as usize, c));
        }
        let out = recs.iter().map(|r| r.1.id).collect();
        let extra_ops = {
            let mut sync = LinkSync::new(&self.base, tid, &mut recs);
            for (rid, fid, raw) in pending_links {
                sync.write(tid, rid, fid, raw, true);
            }
            sync.into_ops(tid, vec![])
        };
        let mut ops = vec![BaseOp::Table(tid, Op::InsertRecords(recs))];
        ops.extend(extra_ops);
        self.run(ops);
        out
    }

    pub fn remove_records(&mut self, tid: TableId, ids: &[RecId]) -> bool {
        let gone: HashSet<RecId> = ids.iter().copied().collect();
        let mut ops = vec![];
        for t in &self.base.tables {
            for f in t.fields.iter().filter(|f| f.ty == FieldType::Link && f.opts.link_table == Some(tid)) {
                let cells: Vec<(RecId, FieldId, Value)> = t.records.iter().filter(|r| t.id != tid || !gone.contains(&r.id)).filter_map(|r| match r.get(f.id) {
                    Value::Links(l) if l.iter().any(|id| gone.contains(id)) => Some((r.id, f.id, Value::Links(l.iter().copied().filter(|id| !gone.contains(id)).collect()))),
                    _ => None,
                }).collect();
                if !cells.is_empty() { ops.push(BaseOp::Table(t.id, Op::SetCells(cells))); }
            }
        }
        ops.push(BaseOp::Table(tid, Op::RemoveRecords(ids.to_vec())));
        self.run(ops)
    }

    pub fn move_records(&mut self, tid: TableId, ids: &[RecId], to: usize) -> bool {
        let ops = self.move_ops(tid, ids, to);
        !ops.is_empty() && self.run(ops)
    }

    fn move_ops(&self, tid: TableId, ids: &[RecId], to: usize) -> Vec<BaseOp> {
        let Some(t) = self.base.table(tid) else { return vec![] };
        let before: Option<RecId> = t.records.iter().skip(to).map(|r| r.id).find(|id| !ids.contains(id));
        let moved: Vec<RecId> = t.records.iter().map(|r| r.id).filter(|id| ids.contains(id)).collect();
        let mut order: Vec<RecId> = t.records.iter().map(|r| r.id).filter(|id| !ids.contains(id)).collect();
        let at = before.and_then(|b| order.iter().position(|id| *id == b)).unwrap_or(order.len());
        let ord = |id: Option<&RecId>| id.and_then(|id| t.record(*id)).map(|r| r.ord.as_str());
        let keys = super::order::keys_between(ord(at.checked_sub(1).and_then(|i| order.get(i))), ord(order.get(at)), moved.len());
        let n = moved.len();
        order.splice(at..at, moved);
        if order.iter().copied().eq(t.records.iter().map(|r| r.id)) { return vec![] }
        vec![BaseOp::Table(tid, Op::Move(order[at..at + n].iter().copied().zip(keys).collect()))]
    }

    pub fn move_kanban_card(&mut self, tid: TableId, stack_field: FieldId, rid: RecId, target_opt: Option<OptId>, target_pos: Option<usize>) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        let (Some(f), Some(r)) = (t.field(stack_field), t.record(rid)) else { return false };
        if f.ty.computed() || !f.ty.select() || self.base.locked.contains(&(rid, stack_field)) { return false; }
        if let Some(oid) = target_opt && f.option(oid).is_none() { return false; }
        let new_val = match target_opt {
            None => Value::Empty,
            Some(oid) if f.ty == FieldType::SingleSelect => Value::Select(vec![oid]),
            Some(oid) => {
                let mut ids = vec![oid];
                if let Value::Select(old) = r.get(stack_field) {
                    for &id in old.iter().skip(1) { if id != oid && !ids.contains(&id) { ids.push(id); } }
                }
                Value::Select(ids)
            }
        };
        let mut ops = if *r.get(stack_field) != new_val { self.cell_ops(tid, vec![(rid, stack_field, new_val)]) } else { vec![] };
        if let Some(to) = target_pos { ops.extend(self.move_ops(tid, &[rid], to)); }
        !ops.is_empty() && self.run(ops)
    }

    pub fn set_cells(&mut self, tid: TableId, cells: Vec<(RecId, FieldId, Value)>) -> bool { let ops = self.cell_ops(tid, cells); self.run(ops) }

    pub fn get_record_body(&self, tid: TableId, rid: RecId) -> Option<&str> {
        self.base.table(tid)?.record(rid)?.body_text()
    }

    pub fn has_record_body(&self, tid: TableId, rid: RecId) -> bool {
        self.get_record_body(tid, rid).is_some()
    }

    pub fn set_record_body(&mut self, tid: TableId, rid: RecId, body_xml: Option<&str>) -> bool {
        let norm = body_xml.and_then(normalize_body);
        self.run_in(tid, vec![Op::SetBodies(vec![(rid, norm, None)])])
    }

    fn cell_ops(&self, tid: TableId, cells: Vec<(RecId, FieldId, Value)>) -> Vec<BaseOp> {
        let Some(t) = self.base.table(tid) else { return vec![] };
        let mut other_cells = vec![];
        let mut link_cells = vec![];
        for (r, f, v) in cells {
            let Some(fl) = t.field(f).filter(|fl| !fl.ty.computed()) else { continue };
            if self.base.locked.contains(&(r, f)) { continue; }
            if fl.ty == FieldType::Link {
                if t.record(r).is_some() {
                    let raw = match v { Value::Links(l) => l, _ => vec![] };
                    link_cells.push((r, f, raw));
                }
            } else {
                other_cells.push((r, f, v));
            }
        }
        if link_cells.is_empty() {
            return if other_cells.is_empty() { vec![] } else { vec![BaseOp::Table(tid, Op::SetCells(other_cells))] };
        }
        let mut empty_recs = [];
        let mut sync = LinkSync::new(&self.base, tid, &mut empty_recs);
        for (rid, fid, raw) in link_cells {
            sync.write(tid, rid, fid, raw, false);
        }
        sync.into_ops(tid, other_cells)
    }

    pub fn add_field(&mut self, tid: TableId, at: Option<usize>, name: &str, ty: FieldType, opts: FieldOpts) -> Option<FieldId> {
        let t = self.base.table(tid)?;
        let name = t.free_field_name(if name.trim().is_empty() { ty.label() } else { name }, None);
        let at = at.unwrap_or(t.fields.len());
        let id = self.base.new_id();
        let mut f = Field { id, name, ty, opts, desc: String::new() };
        f.opts.unique &= ty.keyable();
        let mut ops = vec![];
        if ty == FieldType::Link && f.opts.link_table.is_none() { f.opts.link_table = Some(tid); }
        if ty == FieldType::Link && let Some(other) = f.opts.link_table.filter(|o| f.opts.back == Some(0) && *o != tid) {
            let ot = self.base.table(other)?;
            let (oname, olen) = (ot.free_field_name(&self.base.table(tid)?.name, None), ot.fields.len());
            let bid = self.base.new_id();
            f.opts.back = Some(bid);
            let back = Field { id: bid, name: oname, ty: FieldType::Link, opts: FieldOpts { link_table: Some(tid), back: Some(id), ..Default::default() }, desc: String::new() };
            ops.push(BaseOp::Table(other, Op::InsertField { at: olen, field: back, cells: vec![] }));
        } else if f.opts.back == Some(0) { f.opts.back = None; }
        ops.insert(0, BaseOp::Table(tid, Op::InsertField { at, field: f, cells: vec![] }));
        self.run(ops).then_some(id)
    }

    pub fn duplicate_field(&mut self, tid: TableId, fid: FieldId) -> Option<FieldId> {
        let t = self.base.table(tid)?;
        let at = t.fields.iter().position(|f| f.id == fid)?;
        let mut f = t.fields[at].clone();
        f.name = t.free_field_name(&format!("{} 副本", f.name), None);
        f.opts.back = None;
        let cells: Vec<(RecId, Value)> = if !f.ty.copies() { vec![] } else { t.records.iter().filter_map(|r| r.cells.get(&fid).map(|v| (r.id, v.clone()))).collect() };
        let view_ops: Vec<Op> = t.views.iter().filter(|v| v.opts.order.contains(&fid)).cloned().collect::<Vec<_>>().into_iter().map(Op::SetView).collect();
        let fresh: HashMap<OptId, OptId> = f.opts.options.iter().map(|o| o.id).collect::<Vec<_>>().into_iter().map(|o| (o, self.base.new_id())).collect();
        for o in &mut f.opts.options { o.id = fresh[&o.id]; }
        let cells = cells.into_iter().map(|(r, v)| (r, match v { Value::Select(ids) => Value::Select(ids.iter().map(|i| *fresh.get(i).unwrap_or(i)).collect()), v => v })).collect();
        f.id = self.base.new_id();
        let id = f.id;
        let mut ops = vec![Op::InsertField { at: at + 1, field: f, cells }];
        for op in view_ops {
            let Op::SetView(mut v) = op else { continue };
            let i = v.opts.order.iter().position(|x| *x == fid).unwrap();
            v.opts.order.insert(i + 1, id);
            ops.push(Op::SetView(v));
        }
        self.run_in(tid, ops).then_some(id)
    }

    pub fn change_field(&mut self, tid: TableId, mut new: Field) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        let Some(at) = t.fields.iter().position(|f| f.id == new.id) else { return false };
        let old = t.fields[at].clone();
        new.name = t.free_field_name(&new.name, Some(new.id));
        if at == 0 && !(new.ty.textual() || matches!(new.ty, FieldType::Number | FieldType::Date | FieldType::Formula | FieldType::AutoNumber | FieldType::Currency | FieldType::Phone | FieldType::Email)) { new.ty = old.ty; }
        if !new.ty.keyable() { new.opts.unique = false; }
        if new == old { return false; }
        let mut ops: Vec<BaseOp> = vec![];
        let mut ids = self.base.take_ids();
        let Some(t) = self.base.table(tid) else { self.base.ids = ids; return false };
        let gone_opts = old.opts.options.iter().any(|o| new.option(o.id).is_none());
        let cells = if new.ty != old.ty || (new.ty == FieldType::Link && new.opts.link_table != old.opts.link_table) {
            if new.ty != old.ty && !new.ty.select() { new.opts.options.clear(); }
            let link_ot = if new.ty == FieldType::Link { new.opts.link_table.and_then(|ot| self.base.table(ot)) } else { None };
            Some(t.records.iter().filter_map(|r| {
                let mut v = field::convert(&old, &mut new, r.get(old.id), &mut ids);
                if new.ty == FieldType::Link && let Value::Links(mut l) = v {
                    if let Some(ot) = link_ot { l.retain(|&dst| ot.record(dst).is_some()); }
                    if new.opts.single && l.len() > 1 { l = vec![l[l.len() - 1]]; }
                    v = Value::Links(l).normal();
                }
                (!v.is_empty()).then_some((r.id, v))
            }).collect::<Vec<_>>())
        } else if new.ty == FieldType::Link && !old.opts.single && new.opts.single {
            let mut back_evict: BTreeMap<RecId, Vec<RecId>> = BTreeMap::new();
            let mut changed = false;
            let mut next_cells = vec![];
            for r in &t.records {
                let Value::Links(l) = r.get(old.id) else { continue };
                if l.len() > 1 {
                    changed = true;
                    let keep = l[l.len() - 1];
                    for &dropped in &l[..l.len() - 1] {
                        back_evict.entry(dropped).or_default().push(r.id);
                    }
                    next_cells.push((r.id, Value::Links(vec![keep])));
                } else if !l.is_empty() {
                    next_cells.push((r.id, Value::Links(l.clone())));
                }
            }
            if changed {
                if let (Some(other), Some(back)) = (old.opts.link_table, old.opts.back) && let Some(ot) = self.base.table(other) {
                    let set: Vec<(RecId, FieldId, Value)> = back_evict.into_iter().filter_map(|(dst, drop_src)| {
                        let rec = ot.record(dst)?;
                        let Value::Links(cur) = rec.get(back) else { return None };
                        let next: Vec<RecId> = cur.iter().copied().filter(|id| !drop_src.contains(id)).collect();
                        (next.len() != cur.len()).then_some((dst, back, Value::Links(next).normal()))
                    }).collect();
                    if !set.is_empty() { ops.push(BaseOp::Table(other, Op::SetCells(set))); }
                }
                Some(next_cells)
            } else {
                None
            }
        } else if gone_opts && new.ty.select() {
            Some(t.records.iter().filter_map(|r| match r.get(old.id) {
                Value::Select(ids) => { let v = Value::Select(ids.iter().copied().filter(|id| new.option(*id).is_some()).collect()).normal(); (!v.is_empty()).then_some((r.id, v)) }
                _ => None,
            }).collect())
        } else { None };
        if old.ty == FieldType::Link && let (Some(other), Some(back)) = (old.opts.link_table, old.opts.back) && (new.ty != FieldType::Link || new.opts.link_table != old.opts.link_table) {
            ops.push(BaseOp::Table(other, Op::RemoveField(back)));
            new.opts.back = None;
        }
        if new.ty != FieldType::Link { new.opts.link_table = None; new.opts.back = None; }
        if new.opts.back == Some(0) || (new.opts.back.is_some() && new.opts.back != old.opts.back) { new.opts.back = old.opts.back.filter(|_| new.ty == FieldType::Link && new.opts.link_table == old.opts.link_table); }
        if new.name != old.name {
            for f in t.fields.iter().filter(|f| f.ty == FieldType::Formula && f.id != new.id) {
                let src = formula::rename_field(&f.opts.formula, &old.name, &new.name);
                if src != f.opts.formula { let mut f = f.clone(); f.opts.formula = src; ops.push(BaseOp::Table(tid, Op::SetField { field: f, cells: None })); }
            }
        }
        ops.insert(0, BaseOp::Table(tid, Op::SetField { field: new, cells }));
        self.base.ids = ids;
        self.run(ops)
    }

    pub fn set_unique(&mut self, tid: TableId, fid: FieldId, on: bool) -> bool {
        let Some(f) = self.base.table(tid).and_then(|t| t.field(fid)) else { return false };
        if f.opts.unique == on || (on && !f.ty.keyable()) { return false; }
        let mut f = f.clone();
        f.opts.unique = on;
        self.run_in(tid, vec![Op::SetField { field: f, cells: None }])
    }

    pub fn remove_field(&mut self, tid: TableId, fid: FieldId) -> bool { self.remove_fields(tid, &[fid]) }

    pub fn remove_fields(&mut self, tid: TableId, ids: &[FieldId]) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        let mut ops = vec![];
        for f in ids.iter().filter_map(|id| t.field(*id)) {
            ops.push(BaseOp::Table(tid, Op::RemoveField(f.id)));
            if f.ty == FieldType::Link && let (Some(other), Some(back)) = (f.opts.link_table, f.opts.back) && !(other == tid && ids.contains(&back)) { ops.push(BaseOp::Table(other, Op::RemoveField(back))); }
        }
        !ops.is_empty() && self.run(ops)
    }

    pub fn set_view(&mut self, tid: TableId, view: View) -> bool { self.run_in(tid, vec![Op::SetView(view)]) }

    pub fn edit_view(&mut self, tid: TableId, vid: ViewId, f: impl FnOnce(&mut View)) -> bool {
        let Some(mut v) = self.base.table(tid).and_then(|t| t.view(vid)).cloned() else { return false };
        f(&mut v);
        self.set_view(tid, v)
    }

    pub fn edit_view_joined(&mut self, tid: TableId, vid: ViewId, f: impl FnOnce(&mut View)) -> bool {
        let Some(mut v) = self.base.table(tid).and_then(|t| t.view(vid)).cloned() else { return false };
        f(&mut v);
        self.run_joined(vec![BaseOp::Table(tid, Op::SetView(v))])
    }

    pub fn add_view(&mut self, tid: TableId, kind: ViewKind, name: &str) -> Option<ViewId> {
        let t = self.base.table(tid)?;
        let name = t.free_view_name(if name.is_empty() { kind.label() } else { name });
        let at = t.views.len();
        let mut opts = ViewOpts::default();
        match kind {
            ViewKind::Kanban => opts.stack = t.fields.iter().find(|f| f.ty == FieldType::SingleSelect)
                .or_else(|| t.fields.iter().find(|f| f.ty == FieldType::Person))
                .map(|f| f.id),
            ViewKind::Calendar | ViewKind::Gantt => {
                let mut dates = t.fields.iter().filter(|f| f.ty == FieldType::Date).map(|f| f.id);
                opts.date = dates.next();
                opts.end = if kind == ViewKind::Gantt { dates.next() } else { None };
            }
            ViewKind::Form => if let Some(p) = t.primary().filter(|f| !f.ty.computed()) { opts.required.insert(p.id); },
            ViewKind::Grid => {}
        }
        let id = self.base.new_id();
        self.run_in(tid, vec![Op::InsertView { at, view: View { id, name, kind, opts } }]).then_some(id)
    }

    pub fn duplicate_view(&mut self, tid: TableId, vid: ViewId) -> Option<ViewId> {
        let t = self.base.table(tid)?;
        let at = t.views.iter().position(|v| v.id == vid)?;
        let mut v = t.views[at].clone();
        v.name = t.free_view_name(&format!("{} 副本", v.name));
        v.id = self.base.new_id();
        let id = v.id;
        self.run_in(tid, vec![Op::InsertView { at: at + 1, view: v }]).then_some(id)
    }

    pub fn rename_view(&mut self, tid: TableId, vid: ViewId, name: &str) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        let name = name.trim();
        if name.is_empty() || t.views.iter().any(|v| v.id != vid && v.name == name) { return false; }
        let name = name.to_string();
        self.edit_view(tid, vid, |v| v.name = name)
    }

    pub fn add_table(&mut self, name: &str) -> TableId {
        let t = self.base.blank_table(if name.is_empty() { "未命名数据表" } else { name }, field::now());
        let (id, at) = (t.id, self.base.tables.len());
        self.run(vec![BaseOp::InsertTable { at, table: Box::new(t) }]);
        id
    }

    pub fn remove_table(&mut self, tid: TableId) -> bool {
        if self.base.tables.len() <= 1 { return false; }
        let mut ops = vec![];
        for t in self.base.tables.iter().filter(|t| t.id != tid) {
            for f in t.fields.iter().filter(|f| f.ty == FieldType::Link && f.opts.link_table == Some(tid)) {
                let cells: Vec<(RecId, Value)> = t.records.iter().filter_map(|r| { let s = field::display_in(&self.base, f, r.get(f.id)); (!s.is_empty()).then_some((r.id, Value::Text(s))) }).collect();
                let field = Field { ty: FieldType::Text, opts: FieldOpts::default(), ..f.clone() };
                ops.push(BaseOp::Table(t.id, Op::SetField { field, cells: Some(cells) }));
            }
        }
        ops.push(BaseOp::RemoveTable(tid));
        self.run(ops)
    }

    pub fn rename_table(&mut self, tid: TableId, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || !super::sqlite_name_ok(name) || self.base.tables.iter().any(|t| t.id != tid && t.name.eq_ignore_ascii_case(name)) { return false; }
        self.run_in(tid, vec![Op::Rename(name.to_string())])
    }

    pub fn paste(&mut self, tid: TableId, rows: &[RecId], fields: &[FieldId], text: &[Vec<String>]) -> bool {
        let extra = text.len().saturating_sub(rows.len());
        let new = self.base.new_rec_ids(tid, extra);
        let mut ids = self.base.take_ids();
        let Some(t) = self.base.table(tid) else { self.base.ids = ids; return false };
        let mut table_ops: Vec<Op> = vec![];
        let mut new_recs: Vec<(usize, Record)> = (0..extra).map(|i| (t.records.len() + i, self.blank_record(t, new[i], i as u64))).collect();
        let mut default_links: Vec<(RecId, FieldId, Vec<RecId>)> = vec![];
        for (_, r) in &mut new_recs {
            for f in t.fields.iter().filter(|f| f.ty == FieldType::Link) {
                if let Some(Value::Links(l)) = r.cells.remove(&f.id) && !l.is_empty() {
                    default_links.push((r.id, f.id, l));
                }
            }
        }
        let mut fields_now: HashMap<FieldId, Field> = HashMap::new();
        let mut existing_non_link = vec![];
        let mut pending_links: Vec<(RecId, FieldId, Vec<RecId>, bool)> = vec![];
        for (ri, line) in text.iter().enumerate() {
            for (ci, s) in line.iter().enumerate() {
                let Some(fid) = fields.get(ci) else { break };
                let Some(f) = t.field(*fid).filter(|f| f.ty.copies()) else { continue };
                let is_link = f.ty == FieldType::Link;
                let f = fields_now.entry(*fid).or_insert_with(|| f.clone());
                let v = field::parse_new(f, s, &mut ids);
                match rows.get(ri) {
                    Some(&rid) => {
                        if self.base.locked.contains(&(rid, *fid)) { continue; }
                        if is_link {
                            if t.record(rid).is_some() {
                                let raw = match v { Value::Links(l) => l, _ => vec![] };
                                pending_links.push((rid, *fid, raw, false));
                            }
                        } else {
                            existing_non_link.push((rid, *fid, v));
                        }
                    }
                    None => {
                        let rec = &mut new_recs[ri - rows.len()].1;
                        if is_link {
                            let raw = match v { Value::Links(l) => l, _ => vec![] };
                            pending_links.push((rec.id, *fid, raw, true));
                        } else {
                            rec.set(*fid, v);
                        }
                    }
                }
            }
        }
        for (fid, f) in fields_now { if t.field(fid) != Some(&f) { table_ops.push(Op::SetField { field: f, cells: None }); } }
        let extra_ops = {
            let mut sync = LinkSync::new(&self.base, tid, &mut new_recs);
            for (rid, fid, raw) in default_links {
                sync.write(tid, rid, fid, raw, true);
            }
            for (rid, fid, raw, is_new) in pending_links {
                sync.write(tid, rid, fid, raw, is_new);
            }
            sync.into_ops(tid, existing_non_link)
        };
        if !new_recs.is_empty() { table_ops.push(Op::InsertRecords(new_recs)); }
        let mut ops: Vec<BaseOp> = table_ops.into_iter().map(|o| BaseOp::Table(tid, o)).collect();
        ops.extend(extra_ops);
        self.base.ids = ids;
        self.run(ops)
    }

    pub fn fill_series(&mut self, tid: TableId, src: &[RecId], dst: &[RecId], fields: &[FieldId], up: bool, mode: super::fill::Fill) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        if src.is_empty() || dst.is_empty() { return false; }
        let mut cells = vec![];
        for f in fields.iter().filter_map(|f| t.field(*f)).filter(|f| f.ty.copies()) {
            let from: Vec<Value> = src.iter().filter_map(|r| t.record(*r)).map(|r| r.get(f.id).clone()).collect();
            for (rid, v) in dst.iter().zip(super::fill::series(f, &from, dst.len(), up, mode)) { cells.push((*rid, f.id, v)); }
        }
        self.set_cells(tid, cells)
    }

    pub fn fill(&mut self, tid: TableId, src: &[RecId], dst: &[RecId], fields: &[FieldId]) -> bool {
        let Some(t) = self.base.table(tid) else { return false };
        if src.is_empty() { return false; }
        let mut cells = vec![];
        for (i, rid) in dst.iter().enumerate() {
            let Some(from) = t.record(src[i % src.len()]) else { continue };
            for f in fields.iter().filter(|f| t.field(**f).is_some_and(|f| f.ty.copies())) { cells.push((*rid, *f, from.get(*f).clone())); }
        }
        self.set_cells(tid, cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_view_defaults_and_kanban_move_atomic() {
        let mut d = Doc::new(Base::blank_seeded(0, 7));
        let tid = d.base.tables[0].id;
        let primary = d.base.tables[0].fields[0].id;
        let person = d.add_field(tid, None, "负责人", FieldType::Person, FieldOpts {
            options: vec![SelectOption { id: 11, name: "甲".into(), color: 0 }, SelectOption { id: 12, name: "乙".into(), color: 1 }],
            ..Default::default()
        }).unwrap();
        let kb_person = d.add_view(tid, ViewKind::Kanban, "").unwrap();
        assert_eq!(d.base.table(tid).unwrap().view(kb_person).unwrap().opts.stack, Some(person));
        let status = d.add_field(tid, None, "状态", FieldType::SingleSelect, FieldOpts {
            options: vec![SelectOption { id: 21, name: "待办".into(), color: 0 }, SelectOption { id: 22, name: "进行中".into(), color: 1 }],
            ..Default::default()
        }).unwrap();
        let kb_status = d.add_view(tid, ViewKind::Kanban, "").unwrap();
        assert_eq!(d.base.table(tid).unwrap().view(kb_status).unwrap().opts.stack, Some(status));
        let form = d.add_view(tid, ViewKind::Form, "").unwrap();
        assert_eq!(d.base.table(tid).unwrap().view(form).unwrap().opts.required, [primary].into_iter().collect());

        let ids: Vec<RecId> = d.base.table(tid).unwrap().records.iter().map(|r| r.id).collect();
        assert!(d.set_cells(tid, vec![(ids[0], status, Value::Select(vec![21])), (ids[2], person, Value::Select(vec![11, 12]))]));
        let before = d.base.clone();
        assert!(d.move_kanban_card(tid, status, ids[0], Some(22), Some(3)));
        let t = d.base.table(tid).unwrap();
        assert_eq!(t.record(ids[0]).unwrap().get(status), &Value::Select(vec![22]));
        assert_eq!(t.index_of(ids[0]), Some(2));
        assert!(d.undo());
        assert_eq!(d.base, before);
        assert!(d.redo());
        assert_eq!(d.base.table(tid).unwrap().record(ids[0]).unwrap().get(status), &Value::Select(vec![22]));
        assert_eq!(d.base.table(tid).unwrap().index_of(ids[0]), Some(2));

        assert!(!d.move_kanban_card(tid, status, ids[0], Some(22), Some(2)));
        assert!(!d.move_kanban_card(tid, status, ids[0], Some(999), None));
        assert!(!d.move_kanban_card(tid, primary, ids[0], Some(22), None));
        assert!(d.move_kanban_card(tid, status, ids[0], None, None));
        assert_eq!(d.base.table(tid).unwrap().record(ids[0]).unwrap().get(status), &Value::Empty);

        let extra = d.base.new_id();
        let mut pf = d.base.table(tid).unwrap().field(person).unwrap().clone();
        pf.opts.options.push(SelectOption { id: extra, name: "丙".into(), color: 2 });
        assert!(d.change_field(tid, pf));
        assert!(d.move_kanban_card(tid, person, ids[2], Some(extra), None));
        assert_eq!(d.base.table(tid).unwrap().record(ids[2]).unwrap().get(person), &Value::Select(vec![extra, 12]));
    }

    #[test]
    fn add_records_syncs_two_way_back_links_and_honors_empty_overrides() {
        let mut d = Doc::new(Base::blank_seeded(0, 19));
        let tasks = d.base.tables[0].id;
        let projects = d.add_table("项目");
        let p_rec = d.base.table(projects).unwrap().records[0].id;
        let link = d.add_field(tasks, None, "所属项目", FieldType::Link, FieldOpts {
            link_table: Some(projects),
            back: Some(0),
            ..Default::default()
        }).unwrap();
        let back = d.base.table(tasks).unwrap().field(link).unwrap().opts.back.unwrap();
        let status = d.add_field(tasks, None, "状态", FieldType::SingleSelect, FieldOpts {
            options: vec![SelectOption { id: 31, name: "待办".into(), color: 0 }],
            default: "待办".into(),
            ..Default::default()
        }).unwrap();
        let note = d.add_field(tasks, None, "备注", FieldType::Text, FieldOpts {
            default: "默认备注".into(),
            ..Default::default()
        }).unwrap();

        let before = d.base.clone();
        let added = d.add_records(tasks, None, 1, &[
            (link, Value::Links(vec![p_rec])),
            (status, Value::Empty),
            (note, Value::Empty),
        ]);
        assert_eq!(added.len(), 1);
        let new_id = added[0];
        let t_tasks = d.base.table(tasks).unwrap();
        let rec = t_tasks.record(new_id).unwrap();
        assert_eq!(rec.get(link), &Value::Links(vec![p_rec]));
        assert_eq!(rec.get(status), &Value::Empty);
        assert_eq!(rec.get(note), &Value::Empty);
        assert_eq!(d.base.table(projects).unwrap().record(p_rec).unwrap().get(back), &Value::Links(vec![new_id]));

        assert!(d.undo());
        assert_eq!(d.base.table(tasks).unwrap().records, before.table(tasks).unwrap().records);
        assert_eq!(d.base.table(projects).unwrap().records, before.table(projects).unwrap().records);
        assert_eq!(d.base.table(projects).unwrap().record(p_rec).unwrap().get(back), &Value::Empty);
        assert!(d.redo());
        assert_eq!(d.base.table(projects).unwrap().record(p_rec).unwrap().get(back), &Value::Links(vec![new_id]));
        assert_eq!(d.base.table(tasks).unwrap().record(new_id).unwrap().get(status), &Value::Empty);
        d.check_invariants();
    }

    #[test]
    fn duplicate_paste_and_single_backlink_eviction_preserve_z7_symmetry() {
        let mut d = Doc::new(Base::blank_seeded(0, 29));
        let tasks = d.base.tables[0].id;
        let projects = d.add_table("项目");
        let t_recs: Vec<RecId> = d.base.table(tasks).unwrap().records.iter().map(|r| r.id).collect();
        let p_recs: Vec<RecId> = d.base.table(projects).unwrap().records.iter().map(|r| r.id).collect();
        let link = d.add_field(tasks, None, "所属项目", FieldType::Link, FieldOpts {
            link_table: Some(projects),
            back: Some(0),
            ..Default::default()
        }).unwrap();
        let back = d.base.table(tasks).unwrap().field(link).unwrap().opts.back.unwrap();

        assert!(d.set_cells(tasks, vec![(t_recs[0], link, Value::Links(vec![p_recs[0], p_recs[1]]))]));
        d.check_invariants();

        let dup = d.duplicate_records(tasks, &[t_recs[0]]);
        assert_eq!(dup.len(), 1);
        d.check_invariants();
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![t_recs[0], dup[0]]));
        assert!(d.undo());
        d.check_invariants();
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![t_recs[0]]));

        assert!(d.paste(tasks, &[], &[link], &[vec![format!("{}, {}", p_recs[0], p_recs[2])]]));
        let pasted_id = d.base.table(tasks).unwrap().records.last().unwrap().id;
        d.check_invariants();
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[2]).unwrap().get(back), &Value::Links(vec![pasted_id]));
        assert!(d.undo());
        d.check_invariants();
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[2]).unwrap().get(back), &Value::Empty);

        let mut bf = d.base.table(projects).unwrap().field(back).unwrap().clone();
        bf.opts.single = true;
        assert!(d.change_field(projects, bf));
        d.check_invariants();

        assert!(d.set_cells(tasks, vec![(t_recs[1], link, Value::Links(vec![p_recs[0]]))]));
        d.check_invariants();
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[0]).unwrap().get(link), &Value::Links(vec![p_recs[1]]));
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[1]).unwrap().get(link), &Value::Links(vec![p_recs[0]]));
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![t_recs[1]]));

        assert!(d.set_cells(tasks, vec![
            (t_recs[2], link, Value::Links(vec![p_recs[0]])),
            (t_recs[3], link, Value::Links(vec![p_recs[0]])),
        ]));
        d.check_invariants();
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[1]).unwrap().get(link), &Value::Empty);
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[2]).unwrap().get(link), &Value::Empty);
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[3]).unwrap().get(link), &Value::Links(vec![p_recs[0]]));
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![t_recs[3]]));

        let dup_single = d.duplicate_records(tasks, &[t_recs[3]]);
        assert_eq!(dup_single.len(), 1);
        d.check_invariants();
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[3]).unwrap().get(link), &Value::Links(vec![p_recs[0]]));
        assert_eq!(d.base.table(tasks).unwrap().record(dup_single[0]).unwrap().get(link), &Value::Empty);

        let added = d.add_records(tasks, None, 2, &[(link, Value::Links(vec![p_recs[0]]))]);
        d.check_invariants();
        assert_eq!(d.base.table(tasks).unwrap().record(t_recs[3]).unwrap().get(link), &Value::Empty);
        assert_eq!(d.base.table(tasks).unwrap().record(added[0]).unwrap().get(link), &Value::Empty);
        assert_eq!(d.base.table(tasks).unwrap().record(added[1]).unwrap().get(link), &Value::Links(vec![p_recs[0]]));
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![added[1]]));

        assert!(d.paste(tasks, &[], &[link], &[vec![p_recs[0].to_string()]]));
        let pasted2 = d.base.table(tasks).unwrap().records.last().unwrap().id;
        d.check_invariants();
        assert_eq!(d.base.table(tasks).unwrap().record(added[1]).unwrap().get(link), &Value::Empty);
        assert_eq!(d.base.table(tasks).unwrap().record(pasted2).unwrap().get(link), &Value::Links(vec![p_recs[0]]));
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![pasted2]));

        assert!(d.undo());
        d.check_invariants();
        assert_eq!(d.base.table(projects).unwrap().record(p_recs[0]).unwrap().get(back), &Value::Links(vec![added[1]]));
    }
}
