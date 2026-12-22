pub mod actions;
pub mod calc;
pub mod csv;
pub mod field;
pub mod fill;
pub mod folder;
pub mod formula;
#[cfg(test)]
mod fuzz_tests;
pub mod model;
pub mod obsidian_base;
pub mod ops;
pub mod order;
pub mod query;
pub mod sample;
#[cfg(not(target_family = "wasm"))]
pub mod sqlite;
#[cfg(target_family = "wasm")]
#[path = "sqlite_remote.rs"]
pub mod sqlite;
pub mod wire;

pub use model::*;
pub use ops::{BaseOp, Dirty, Doc, Op};

pub const DEFAULT_HEIGHT: f32 = 420.;

pub fn sqlite_name_ok(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    !n.trim().is_empty() && n.trim() == n && !n.starts_with('_') && !l.starts_with("sqlite_") && l != "id" && !n.contains('\0')
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableRef {
    pub doc_id: Option<String>,
    pub src: String,
    pub table: Option<String>,
    pub view: Option<String>,
    pub height: f32,
    pub width: Option<f32>,
}

impl TableRef {
    pub fn new(src: impl Into<String>) -> Self { TableRef { doc_id: None, src: src.into(), table: None, view: None, height: DEFAULT_HEIGHT, width: None } }
}

pub fn file_doc(title: &str, rel: &str) -> crate::model::Document {
    let mut doc = crate::model::Document::default();
    doc.title = crate::model::RichText::plain(title);
    doc.blocks = vec![crate::model::Block::new(crate::model::BlockKind::DataTable(TableRef::new(rel)), crate::model::RichText::default())];
    doc
}

pub fn shown<'a>(base: &'a Base, r: &TableRef) -> Option<(&'a Table, &'a View)> {
    let t = r.table.as_deref().and_then(|n| base.table_named(n)).or(base.tables.first())?;
    let v = r.view.as_deref().and_then(|n| t.views.iter().find(|v| v.name == n)).or(t.views.first())?;
    Some((t, v))
}

pub fn block_markdown(root: &std::path::Path, r: &TableRef) -> String {
    if !sqlite::available() { return String::new() }
    let Ok(base) = sqlite::load(&root.join(&r.src)) else { return String::new() };
    let base = Doc::new(base).base;
    let Some((t, v)) = shown(&base, r) else { return String::new() };
    csv::to_markdown(&base, t, v, &query::run(&base, t, v).records)
}

pub fn block_text(root: &std::path::Path, r: &TableRef) -> String {
    if !sqlite::available() { return String::new() }
    let Ok(base) = sqlite::load(&root.join(&r.src)) else { return String::new() };
    let base = Doc::new(base).base;
    base.tables.iter().map(|t| csv::plain_text(&base, t)).collect::<Vec<_>>().join("\n")
}

#[cfg(not(target_family = "wasm"))]
pub fn note_links(root: &std::path::Path, rel: &str) -> Vec<(String, usize, String)> {
    let Ok(base) = sqlite::load(&root.join(rel)) else { return vec![] };
    let mut out = vec![];
    for t in &base.tables {
        let notes: Vec<&Field> = t.fields.iter().filter(|f| f.ty == FieldType::Note).collect();
        if notes.is_empty() { continue }
        for (i, r) in t.records.iter().enumerate() {
            for f in &notes {
                let Value::Text(href) = r.get(f.id) else { continue };
                let Some(note) = field::note_rel(rel, href) else { continue };
                let title = t.primary().filter(|p| p.ty != FieldType::Note).map(|p| field::display_in(&base, p, r.get(p.id))).unwrap_or_default();
                out.push((note, i, if title.trim().is_empty() { format!("#{}", i + 1) } else { title.replace(['\n', '\r'], " ") }));
            }
        }
    }
    out
}
#[cfg(target_family = "wasm")]
pub fn note_links(_root: &std::path::Path, _rel: &str) -> Vec<(String, usize, String)> { vec![] }

pub fn diff_text(path: &std::path::Path) -> String {
    if !sqlite::available() { return String::new() }
    let Ok(base) = sqlite::load(path) else { return String::new() };
    let base = Doc::new(base).base;
    let Some((t, v)) = base.tables.first().and_then(|t| Some((t, t.views.first()?))) else { return String::new() };
    let recs = query::run(&base, t, v).records;
    let mut out = csv::export(&base, t, v, &recs).iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
    for &i in &recs {
        if let Some(r) = t.records.get(i) && let Some(body) = r.body_text() {
            let txt = body_plain_text(body);
            if !txt.trim().is_empty() {
                if !out.is_empty() { out.push('\n'); }
                out.push_str(&format!("[#{}]\n{txt}", r.id));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum BodyMerge {
    Clean(Option<String>),
    Conflict { merged: Option<String>, theirs: Option<String>, regions: Vec<crate::merge::Conflict> },
}

pub fn merge_body_xml(base: Option<&str>, ours: Option<&str>, theirs: Option<&str>) -> BodyMerge {
    let base = base.and_then(normalize_body);
    let ours = ours.and_then(normalize_body);
    let theirs = theirs.and_then(normalize_body);
    if ours == theirs || base == ours { return BodyMerge::Clean(theirs); }
    if base == theirs { return BodyMerge::Clean(ours); }
    match (base.as_deref(), ours.as_deref(), theirs.as_deref()) {
        (Some(b), Some(o), Some(t)) => {
            let (bd, od, td) = (parse_body_doc(b), parse_body_doc(o), parse_body_doc(t));
            match crate::merge::merge3(&bd, &od, &td) {
                crate::merge::Merge::Clean(d) => BodyMerge::Clean(serialize_body_doc(&d)),
                crate::merge::Merge::Conflicts { merged, regions } => BodyMerge::Conflict {
                    merged: serialize_body_doc(&merged),
                    theirs,
                    regions,
                },
            }
        }
        (None, Some(o), Some(t)) => {
            let bd = crate::model::Document::default();
            let (od, td) = (parse_body_doc(o), parse_body_doc(t));
            match crate::merge::merge3(&bd, &od, &td) {
                crate::merge::Merge::Clean(d) => BodyMerge::Clean(serialize_body_doc(&d)),
                crate::merge::Merge::Conflicts { merged, regions } => BodyMerge::Conflict {
                    merged: serialize_body_doc(&merged),
                    theirs,
                    regions,
                },
            }
        }
        _ => BodyMerge::Conflict { merged: ours, theirs, regions: vec![] },
    }
}

pub fn merge_record_bodies(base: &Base, ours: &mut Base, theirs: &Base) -> Vec<(TableId, RecId, Vec<crate::merge::Conflict>)> {
    let mut conflicts = vec![];
    for ot in &mut ours.tables {
        let bt = base.table(ot.id);
        let tt = theirs.table(ot.id);
        for rec in &mut ot.records {
            let b_body = bt.and_then(|t| t.record(rec.id)).and_then(Record::body_text);
            let o_body = rec.body_text().map(str::to_string);
            let t_rec = tt.and_then(|t| t.record(rec.id));
            let t_body = t_rec.and_then(Record::body_text);
            if b_body == o_body.as_deref() && b_body == t_body { continue; }
            match merge_body_xml(b_body, o_body.as_deref(), t_body) {
                BodyMerge::Clean(next) => {
                    if rec.body != next {
                        rec.body = next.clone();
                        rec.body_updated = next.as_ref().map(|_| {
                            t_rec.and_then(|r| r.body_updated).unwrap_or_else(field::now).max(rec.body_updated.unwrap_or(0))
                        });
                    }
                }
                BodyMerge::Conflict { merged, regions, .. } => {
                    rec.body = merged.clone();
                    rec.body_updated = merged.as_ref().map(|_| field::now());
                    conflicts.push((ot.id, rec.id, regions));
                }
            }
        }
    }
    conflicts
}

pub fn block_grid(root: &std::path::Path, r: &TableRef) -> Vec<Vec<String>> {
    if !sqlite::available() { return vec![] }
    let Ok(base) = sqlite::load(&root.join(&r.src)) else { return vec![] };
    let base = Doc::new(base).base;
    let Some((t, v)) = shown(&base, r) else { return vec![] };
    csv::export(&base, t, v, &query::run(&base, t, v).records)
}

#[derive(Clone, Debug, Default)]
pub struct Still {
    pub base: Base,
    pub table: TableId,
    pub view: View,
    pub rows: Vec<query::Row>,
    pub numbers: Vec<usize>,
    pub tints: Vec<Option<u8>>,
    pub more: bool,
    pub more_cols: bool,
}

impl Still {
    pub fn of(base: &Base, r: &TableRef, rows: usize, width: f32) -> Option<Still> {
        let (t, v) = shown(base, r)?;
        let result = query::run(base, t, v);
        let today = field::today();
        let place: std::collections::HashMap<usize, usize> = result.records.iter().enumerate().map(|(p, i)| (*i, p)).collect();
        let mut ids: std::collections::HashSet<FieldId> = Default::default();
        let mut x = 0.;
        let mut more_cols = false;
        for (ci, f) in t.visible_fields(v).into_iter().enumerate() {
            if ci >= v.opts.frozen.max(1) && x >= width { more_cols = true; break }
            ids.insert(f.id);
            x += t.width(v, f.id);
        }
        let mut cut = Table { id: t.id, name: t.name.clone(), fields: t.fields.iter().filter(|f| ids.contains(&f.id) || t.primary().is_some_and(|p| p.id == f.id)).cloned().collect(), ..Default::default() };
        let mut still = Still { table: t.id, view: v.clone(), more: result.rows.len() > rows, more_cols, ..Default::default() };
        for row in result.rows.iter().take(rows) {
            match row {
                query::Row::Record(i) => {
                    let rec = &t.records[*i];
                    still.numbers.push(place.get(i).map_or(0, |p| p + 1));
                    still.tints.push(query::row_color(base, t, rec, v, today));
                    still.rows.push(query::Row::Record(cut.records.len()));
                    let mut rec = rec.clone();
                    rec.cells.retain(|f, _| ids.contains(f));
                    cut.records.push(rec);
                }
                g => { still.numbers.push(0); still.tints.push(None); still.rows.push(g.clone()); }
            }
        }
        let mut linked: Vec<Table> = vec![];
        for f in cut.fields.iter().filter(|f| f.ty == FieldType::Link) {
            let Some(other) = f.opts.link_table.and_then(|id| base.table(id)) else { continue };
            let named: std::collections::HashSet<RecId> = cut.records.iter().flat_map(|r| match r.get(f.id) { Value::Links(ids) => ids.clone(), _ => vec![] }).collect();
            let at = match linked.iter().position(|l| l.id == other.id) { Some(p) => p, None => { linked.push(Table { id: other.id, name: other.name.clone(), fields: other.fields.clone(), ..Default::default() }); linked.len() - 1 } };
            for rec in other.records.iter().filter(|r| named.contains(&r.id)) { if linked[at].record(rec.id).is_none() { linked[at].records.push(rec.clone()); } }
        }
        if let Some(p) = linked.iter().position(|l| l.id == cut.id) { let own = linked.remove(p); for r in own.records { if cut.record(r.id).is_none() { cut.records.push(r); } } }
        still.base.tables.push(cut);
        still.base.tables.extend(linked);
        Some(still)
    }

    pub fn table(&self) -> Option<&Table> { self.base.table(self.table) }
}

pub fn block_still(root: &std::path::Path, r: &TableRef, rows: usize, width: f32) -> Option<Still> {
    if !sqlite::available() { return Still::of(&sample::demo(field::now()), r, rows, width) }
    let base = Doc::new(sqlite::load(&root.join(&r.src)).ok()?).base;
    Still::of(&base, r, rows, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_keeps_what_shows() {
        let base = Doc::new(sample::demo(field::now())).base;
        let r = TableRef::new("x.sqlite");
        let (t, v) = shown(&base, &r).unwrap();
        let s = Still::of(&base, &r, 5, 700.).unwrap();
        let cut = s.table().unwrap();
        let want = query::run(&base, t, v);
        assert_eq!(s.rows.len(), 5.min(want.rows.len()));
        assert_eq!(s.numbers, (1..=s.rows.len()).collect::<Vec<_>>());
        for (row, i) in s.rows.iter().zip(&want.records) {
            let query::Row::Record(j) = row else { panic!("a group") };
            let (a, b) = (&cut.records[*j], &t.records[*i]);
            assert_eq!(a.id, b.id);
            for f in &cut.fields { assert_eq!(a.get(f.id), b.get(f.id)); }
        }
        let shown: Vec<&str> = cut.visible_fields(&s.view).iter().map(|f| f.name.as_str()).collect();
        let all: Vec<&str> = t.visible_fields(v).iter().map(|f| f.name.as_str()).collect();
        assert_eq!(shown, all[..4]);
        let s = Still::of(&base, &r, 50, 1e9).unwrap();
        let cut = s.table().unwrap();
        let link = cut.fields.iter().find(|f| f.ty == FieldType::Link).unwrap();
        let other = s.base.table(link.opts.link_table.unwrap()).unwrap();
        for rec in &cut.records { if let Value::Links(ids) = rec.get(link.id) { for id in ids { assert!(other.record(*id).is_some()); } } }
        assert!(other.records.len() <= base.table(other.id).unwrap().records.len());
        let first = t.records.iter().find(|x| x.id == cut.records[0].id).unwrap();
        assert_eq!(field::display_in(&s.base, link, cut.records[0].get(link.id)), field::display_in(&base, link, first.get(link.id)));
    }
}
