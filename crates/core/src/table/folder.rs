use super::*;
use crate::props::{self, Kind, Value as PV};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Folder {
    pub dir: PathBuf,
    pub table: TableId,
    pub title: FieldId,
    pub rows: HashMap<RecId, Row>,
    pub cols: HashMap<FieldId, String>,
    pub raw: HashMap<(RecId, FieldId), String>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub file: String,
    pub title: String,
    pub props: HashMap<FieldId, PV>,
    pub has_body: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Props { file: PathBuf, renames: Vec<(String, String)>, sets: Vec<(String, Option<PV>)> },
    Create { rec: RecId, title: String, sets: Vec<(String, PV)> },
    Rename { file: PathBuf, title: String },
    Trash { rec: RecId, file: PathBuf },
}

pub fn page_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && page_kind(n).is_some())
        .collect();
    v.sort_by(|a, b| crate::natural::cmp(a, b));
    v
}

pub fn page_kind(name: &str) -> Option<bool> {
    let l = name.to_ascii_lowercase();
    if l.ends_with(".md") || l.ends_with(".markdown") { Some(true) } else if l.ends_with(".xml") { Some(false) } else { None }
}

pub fn read_page(path: &Path) -> std::io::Result<(String, String)> {
    let (title, yaml, _) = read_page_meta(path)?;
    Ok((title, yaml))
}

fn read_page_meta(path: &Path) -> std::io::Result<(String, String, bool)> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s).to_string();
    if crate::doc_crypto::is_encrypted_file(path) {
        return Ok((stem, String::new(), false));
    }
    let text = std::fs::read_to_string(path)?;
    if crate::doc_crypto::is_encrypted_bytes(text.as_bytes()) {
        return Ok((stem, String::new(), false));
    }
    Ok(match page_kind(name) {
        Some(false) => {
            let doc = crate::docxml::parse(&text).map_err(|e| std::io::Error::other(e.to_string()))?;
            let t = doc.title.text.trim().to_string();
            let has_body = !blocks_are_empty(&doc.blocks);
            (if t.is_empty() { stem } else { t }, doc.props.unwrap_or_default(), has_body)
        }
        _ => {
            let (front, body) = crate::markdown::front_matter(text.trim_start_matches('\u{feff}'));
            (stem, crate::markdown::front_yaml(front).to_string(), !body.trim().is_empty())
        }
    })
}

pub fn read_body_doc(path: &Path) -> std::io::Result<crate::model::Document> {
    if crate::doc_crypto::is_encrypted_file(path) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "encrypted document"));
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let text = std::fs::read_to_string(path)?;
    if crate::doc_crypto::is_encrypted_bytes(text.as_bytes()) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "encrypted document"));
    }
    let blocks = match page_kind(name) {
        Some(false) => crate::docxml::parse(&text).map_err(|e| std::io::Error::other(e.to_string()))?.blocks,
        _ => crate::markdown::parse_file(&text, "", path.parent()).blocks,
    };
    Ok(crate::model::Document {
        blocks: if blocks.is_empty() { vec![crate::model::Block::text("")] } else { blocks },
        ..Default::default()
    })
}

pub fn read_page_body(path: &Path) -> std::io::Result<Option<String>> {
    let doc = read_body_doc(path)?;
    Ok(serialize_body_doc(&doc))
}

pub fn edit_page_body(name: &str, text: &str, base: Option<&Path>, body: &crate::model::Document) -> std::io::Result<Option<String>> {
    let empty = blocks_are_empty(&body.blocks);
    let out = match page_kind(name) {
        Some(false) => {
            let mut doc = crate::docxml::parse(text).map_err(|e| std::io::Error::other(e.to_string()))?;
            let next_blocks = if empty { vec![crate::model::Block::text("")] } else { body.blocks.clone() };
            if doc.blocks == next_blocks { return Ok(None); }
            doc.blocks = next_blocks;
            crate::docxml::serialize(&doc)
        }
        _ => {
            let bom = if text.starts_with('\u{feff}') { "\u{feff}" } else { "" };
            let rest = &text[bom.len()..];
            let (front, _) = crate::markdown::front_matter(rest);
            let written = if empty {
                front.to_string()
            } else {
                let clean = crate::model::Document { blocks: body.blocks.clone(), ..Default::default() };
                crate::markdown::write_file_with(&clean, front, &crate::markdown::Options { original: Some(rest), base, ..Default::default() }).text
            };
            format!("{bom}{written}")
        }
    };
    if out == text { Ok(None) } else { Ok(Some(out)) }
}

pub fn write_body_doc(path: &Path, body: &crate::model::Document) -> std::io::Result<bool> {
    if crate::lock::lock_flag(path) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "file is locked"));
    }
    let raw = std::fs::read(path)?;
    if crate::doc_crypto::is_encrypted_bytes(&raw) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "file is encrypted"));
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let text = String::from_utf8(raw).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let Some(out) = edit_page_body(name, &text, path.parent(), body)? else { return Ok(false) };
    crate::store::write_atomic(path, out.as_bytes()).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(true)
}

pub fn write_page_body(path: &Path, body_xml: Option<&str>) -> std::io::Result<bool> {
    let doc = match body_xml.and_then(normalize_body) {
        Some(xml) => parse_body_doc(&xml),
        None => crate::model::Document::default(),
    };
    write_body_doc(path, &doc)
}

fn col_id(key: &str, taken: &HashSet<u64>) -> FieldId { stable_id(IdKind::Field, hash(key), 0, 0, |x| taken.contains(&x)) }
fn rec_id(file: &str, taken: &HashSet<u64>) -> RecId { stable_id(IdKind::Record, hash(file), 0, 0, |x| taken.contains(&x)) }
fn opt_id(field: FieldId, name: &str, taken: &HashSet<u64>) -> OptId { stable_id(IdKind::Option, hash(name), field, 0, |x| taken.contains(&x)) }
fn hash(s: &str) -> u64 { s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) }

fn class(v: &PV, key: &str) -> Option<FieldType> {
    Some(match v.kind(key)? { Kind::Text => FieldType::Text, Kind::List => FieldType::MultiSelect, Kind::Number => FieldType::Number, Kind::Checkbox => FieldType::Checkbox, Kind::Date | Kind::DateTime => FieldType::Date })
}

fn column_type(values: &[&PV], key: &str) -> (FieldType, bool) {
    let mut n: Vec<(FieldType, usize)> = vec![];
    for v in values { if let Some(c) = class(v, key) { match n.iter_mut().find(|(t, _)| *t == c) { Some(e) => e.1 += 1, None => n.push((c, 1)) } } }
    let most = n.iter().map(|e| e.1).max().unwrap_or(0);
    let ty = if most == 0 || n.iter().any(|e| e.0 == FieldType::Text && e.1 == most) { FieldType::Text } else { n.iter().find(|e| e.1 == most).map_or(FieldType::Text, |e| e.0) };
    (ty, ty == FieldType::Date && values.iter().any(|v| matches!(v, PV::DateTime(_))))
}

fn fits(ty: FieldType, v: &PV) -> bool {
    match (ty, v) {
        (FieldType::Text, PV::Text(_)) | (FieldType::MultiSelect, PV::List(_)) | (FieldType::Checkbox, PV::Checkbox(_)) => true,
        (FieldType::Number, PV::Number(n)) => n.trim().parse::<f64>().is_ok(),
        (FieldType::Date, PV::Date(d) | PV::DateTime(d)) => date_ms(d).is_some(),
        _ => false,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cache(HashMap<String, (u64, String, String, bool)>);

pub fn file_stamp(path: &Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64;
    Some(t ^ m.len().rotate_left(48))
}

pub fn load(dir: &Path, name: &str, views: Option<&str>) -> std::io::Result<(Base, Folder)> {
    load_with(dir, name, views, &mut Cache::default(), &std::sync::atomic::AtomicUsize::new(0))
}

pub fn load_with(dir: &Path, name: &str, views: Option<&str>, cache: &mut Cache, done: &std::sync::atomic::AtomicUsize) -> std::io::Result<(Base, Folder)> {
    if !dir.is_dir() { return Err(std::io::Error::new(std::io::ErrorKind::NotFound, dir.display().to_string())) }
    let files = page_files(dir);
    let mut pages = vec![];
    for f in &files {
        let path = dir.join(f);
        let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap_or_default();
        let recent = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .is_none_or(|t| now.saturating_sub(t) < std::time::Duration::from_secs(2));
        let stamp = if recent { 0 } else { file_stamp(&path).unwrap_or(0) };
        let read = match cache.0.get(f) { Some((s, t, y, hb)) if *s == stamp && stamp != 0 => Some((t.clone(), y.clone(), *hb)), _ => read_page_meta(&path).ok() };
        done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some((title, yaml, has_body)) = read else { continue };
        cache.0.insert(f.clone(), (stamp, title.clone(), yaml.clone(), has_body));
        pages.push((f.clone(), title, props::parse(&yaml), yaml, has_body));
    }
    cache.0.retain(|f, _| files.contains(f));
    let mut keys: Vec<String> = vec![];
    let mut values: HashMap<String, Vec<&PV>> = HashMap::new();
    for (_, _, ps, _, _) in &pages {
        for p in ps {
            if !keys.contains(&p.key) { keys.push(p.key.clone()) }
            if !(matches!(p.value, PV::Text(ref t) if t.is_empty())) { values.entry(p.key.clone()).or_default().push(&p.value) }
        }
    }
    let mut taken: HashSet<u64> = HashSet::new();
    let take = |id: u64, taken: &mut HashSet<u64>| { taken.insert(id); id };
    let table = take(stable_id(IdKind::Table, hash(name), 0, 0, |_| false), &mut taken);
    let title = take(col_id("\u{0}title", &taken), &mut taken);
    let mut t = Table { id: table, name: name.to_string(), next_auto: 1, ..Default::default() };
    t.fields.push(Field { id: title, name: "标题".into(), ty: FieldType::Text, opts: FieldOpts::default(), desc: String::new() });
    let mut folder = Folder { dir: dir.to_path_buf(), table, title, ..Default::default() };
    for k in &keys {
        let id = take(col_id(k, &taken), &mut taken);
        let (ty, time) = column_type(values.get(k).map_or(&[][..], Vec::as_slice), k);
        let mut opts = FieldOpts { time, ..Default::default() };
        if ty == FieldType::MultiSelect {
            let mut names: Vec<String> = vec![];
            for (_, _, ps, _, _) in &pages { for p in ps.iter().filter(|p| &p.key == k && matches!(p.value, PV::List(_))) { for i in p.value.items() { if !names.contains(&i) { names.push(i) } } } }
            for (n, nm) in names.into_iter().enumerate() {
                let oid = take(opt_id(id, &nm, &taken), &mut taken);
                opts.options.push(SelectOption { id: oid, name: nm, color: (n % 10) as u8 });
            }
        }
        t.fields.push(Field { id, name: k.clone(), ty, opts, desc: String::new() });
        folder.cols.insert(id, k.clone());
    }
    let mut locked = HashSet::new();
    let ords = order::keys_between(None, None, pages.len());
    for ((file, ttl, ps, yaml, has_body), ord) in pages.into_iter().zip(ords) {
        let id = take(rec_id(&file, &taken), &mut taken);
        let modified = std::fs::metadata(dir.join(&file)).and_then(|m| m.modified()).ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64 + crate::time::local_offset() * 1000);
        let mut r = Record { id, created: modified, modified, auto: t.next_auto, ord, ..Default::default() };
        t.next_auto += 1;
        r.cells.insert(title, Value::Text(ttl.clone()));
        for f in &t.fields[1..] {
            let Some(p) = ps.iter().find(|p| p.key == f.name) else { continue };
            if matches!(p.value, PV::Text(ref s) if s.is_empty()) { continue }
            let v = if fits(f.ty, &p.value) { cell_of(f, &p.value) } else {
                locked.insert((id, f.id));
                folder.raw.insert((id, f.id), yaml[p.span.clone()].trim_end_matches(['\n', '\r']).to_string());
                Value::Text(p.value.display())
            };
            if !v.is_empty() || locked.contains(&(id, f.id)) { r.cells.insert(f.id, v); }
        }
        let props = written(&t, &locked, &folder.raw, &r);
        folder.rows.insert(id, Row { file, title: ttl, props, has_body });
        t.records.push(r);
    }
    let by_key: HashMap<&str, FieldId> = t.fields.iter().skip(1).map(|f| (f.name.as_str(), f.id)).collect();
    t.views = views.map(|j| views_from(j, title, &by_key)).filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![View { id: stable_id(IdKind::View, 1, table, 0, |x| taken.contains(&x)), name: "表格视图".into(), kind: ViewKind::Grid, opts: ViewOpts::default() }]);
    taken.extend(t.views.iter().map(|v| v.id));
    let mut base = Base { locked, ..Default::default() };
    base.ids.take(taken);
    base.tables.push(t);
    Ok((base, folder))
}

fn cell_of(f: &Field, v: &PV) -> Value {
    match (f.ty, v) {
        (FieldType::MultiSelect, v) => Value::Select(v.items().iter().filter_map(|i| f.opts.options.iter().find(|o| &o.name == i).map(|o| o.id)).collect()),
        (FieldType::Number, PV::Number(n)) => n.trim().parse::<f64>().map_or(Value::Text(n.clone()), Value::Number),
        (FieldType::Checkbox, PV::Checkbox(b)) => Value::Bool(*b),
        (FieldType::Date, PV::Date(d) | PV::DateTime(d)) => date_ms(d).map_or(Value::Text(d.clone()), Value::Date),
        (_, PV::Raw(_)) => Value::Text(v.display()),
        _ => Value::Text(v.display()),
    }
}

fn date_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let (d, t) = s.split_once(['T', ' ']).unwrap_or((s, ""));
    let mut p = d.splitn(3, '-');
    let (y, m, dd) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    let mut q = t.split(':');
    let (h, mi) = (q.next().and_then(|x| x.parse().ok()).unwrap_or(0), q.next().and_then(|x| x.get(..2)).and_then(|x| x.parse().ok()).unwrap_or(0));
    Some(field::date_ms(y, m, dd, h, mi))
}

fn prop_of(f: &Field, v: &Value) -> Option<PV> {
    Some(match v {
        Value::Empty => return None,
        Value::Text(s) if s.is_empty() => return None,
        Value::Text(s) => PV::Text(s.clone()),
        Value::Number(n) => PV::Number(if n.fract() == 0. && n.abs() < 1e15 { format!("{}", *n as i64) } else { n.to_string() }),
        Value::Bool(b) => PV::Checkbox(*b),
        Value::Date(ms) => { let (y, m, d, h, mi) = field::date_parts(*ms); if f.opts.time { PV::DateTime(format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}")) } else { PV::Date(format!("{y:04}-{m:02}-{d:02}")) } }
        Value::Select(ids) => PV::List(ids.iter().filter_map(|i| f.option(*i).map(|o| o.name.clone())).collect()),
        _ => return None,
    })
}

fn written(t: &Table, locked: &HashSet<(RecId, FieldId)>, raw: &HashMap<(RecId, FieldId), String>, r: &Record) -> HashMap<FieldId, PV> {
    t.fields[1..].iter().filter(|f| writable(f)).filter_map(|f| {
        let v = if locked.contains(&(r.id, f.id)) { raw.get(&(r.id, f.id)).map(|l| PV::Raw(l.clone())) } else { prop_of(f, r.get(f.id)) };
        v.map(|v| (f.id, v))
    }).collect()
}

fn writable(f: &Field) -> bool { !matches!(f.ty, FieldType::Formula | FieldType::Lookup | FieldType::AutoNumber | FieldType::CreatedTime | FieldType::ModifiedTime | FieldType::Link | FieldType::Attachment | FieldType::Note) }

pub fn plan(f: &Folder, base: &Base, dirty: &Dirty) -> Vec<Change> {
    let Some(t) = base.table(f.table) else { return vec![] };
    let mut out = vec![];
    let mut renames: Vec<(FieldId, String, String)> = vec![];
    let mut gone: Vec<(FieldId, String)> = vec![];
    if dirty.schema.contains(&f.table) {
        for (id, key) in &f.cols {
            match t.field(*id) { Some(fl) if fl.name != *key => renames.push((*id, key.clone(), fl.name.clone())), Some(_) => {}, None => gone.push((*id, key.clone())) }
        }
    }
    let rows = dirty.rows.get(&f.table);
    let removed = dirty.removed.get(&f.table);
    let mut files: BTreeMap<String, (Vec<(String, String)>, Vec<(String, Option<PV>)>)> = BTreeMap::new();
    for (id, row) in &f.rows {
        if removed.is_some_and(|r| r.contains(id)) { out.push(Change::Trash { rec: *id, file: f.dir.join(&row.file) }); continue }
        let e = files.entry(row.file.clone()).or_default();
        e.0 = renames.iter().filter(|r| row.props.contains_key(&r.0)).map(|r| (r.1.clone(), r.2.clone())).collect();
        e.1.extend(gone.iter().filter(|g| row.props.contains_key(&g.0)).map(|g| (g.1.clone(), None)));
        let Some(r) = t.record(*id) else { continue };
        if !rows.is_some_and(|s| s.contains(id)) && !dirty.schema.contains(&f.table) { continue }
        for fl in t.fields[1..].iter().filter(|fl| writable(fl)) {
            let was = row.props.get(&fl.id);
            if base.locked.contains(&(*id, fl.id)) {
                if was.is_none() && let Some(lines) = f.raw.get(&(*id, fl.id)) { e.1.push((fl.name.clone(), Some(PV::Raw(lines.clone())))) }
                continue
            }
            let now = prop_of(fl, r.get(fl.id));
            if now.as_ref() != was { e.1.push((fl.name.clone(), now)) }
        }
        if let Some(Value::Text(ttl)) = r.cells.get(&f.title).cloned().or(Some(Value::Text(String::new()))) && ttl.trim() != row.title && !ttl.trim().is_empty() {
            out.push(Change::Rename { file: f.dir.join(&row.file), title: ttl.trim().to_string() });
        }
    }
    for (file, (renames, sets)) in files { if !renames.is_empty() || !sets.is_empty() { out.insert(0, Change::Props { file: f.dir.join(file), renames, sets }) } }
    for r in &t.records {
        if f.rows.contains_key(&r.id) || !rows.is_some_and(|s| s.contains(&r.id)) { continue }
        let title = match r.get(f.title) { Value::Text(s) if !s.trim().is_empty() => s.trim().to_string(), _ => String::new() };
        let sets = t.fields[1..].iter().filter(|fl| writable(fl)).filter_map(|fl| prop_of(fl, r.get(fl.id)).map(|v| (fl.name.clone(), v))).collect();
        out.push(Change::Create { rec: r.id, title, sets });
    }
    out
}

pub fn apply(file: &Path, renames: &[(String, String)], sets: &[(String, Option<PV>)]) -> std::io::Result<bool> {
    if crate::lock::lock_flag(file) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "file is locked"));
    }
    let raw = std::fs::read(file)?;
    if crate::doc_crypto::is_encrypted_bytes(&raw) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "file is encrypted"));
    }
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let text = String::from_utf8(raw).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let Some(out) = edit_page(name, &text, renames, sets)? else { return Ok(false) };
    crate::store::write_atomic(file, out.as_bytes()).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(true)
}

pub fn edit_page(name: &str, text: &str, renames: &[(String, String)], sets: &[(String, Option<PV>)]) -> std::io::Result<Option<String>> {
    let edit = |yaml: &str| {
        let mut y = yaml.to_string();
        for (a, b) in renames { if props::get(&y, a).is_some() && props::get(&y, b).is_none() { y = props::rename(&y, a, b) } }
        for (k, v) in sets {
            y = match v { Some(v) => props::set(&y, k, v), None if props::get(&y, k).is_some() => props::remove(&y, k), None => y };
        }
        y
    };
    let out = match page_kind(name) {
        Some(false) => {
            let mut doc = crate::docxml::parse(text).map_err(|e| std::io::Error::other(e.to_string()))?;
            let y = edit(doc.props.as_deref().unwrap_or_default());
            if doc.props.as_deref().unwrap_or_default() == y { return Ok(None) }
            doc.props = (!props::is_empty(&y)).then_some(y);
            crate::docxml::serialize(&doc)
        }
        _ => {
            let bom = if text.starts_with('\u{feff}') { "\u{feff}" } else { "" };
            let (front, body) = crate::markdown::front_matter(&text[bom.len()..]);
            let was = crate::markdown::front_yaml(front);
            let y = edit(was);
            if y == was { return Ok(None) }
            format!("{bom}{}{body}", crate::markdown::framed_front(&y, front))
        }
    };
    Ok(Some(out))
}

pub fn new_page(sets: &[(String, PV)]) -> String {
    let mut y = String::new();
    for (k, v) in sets { y = props::set(&y, k, v) }
    crate::markdown::framed_front(&y, "")
}

impl Folder {
    pub fn adopt(&mut self, base: &Base, rec: RecId, file: &str, title: &str) {
        let Some(r) = base.table(self.table).and_then(|t| t.record(rec)) else { return };
        let props = written(base.table(self.table).unwrap_or(&Table::default()), &base.locked, &self.raw, r);
        let has_body = read_page_meta(&self.dir.join(file)).is_ok_and(|(_, _, hb)| hb);
        self.rows.insert(rec, Row { file: file.to_string(), title: title.trim().to_string(), props, has_body });
    }

    pub fn settle(&mut self, base: &Base, created: &[(RecId, String)], renamed: &[(String, String)]) {
        let Some(t) = base.table(self.table) else { return };
        for (rec, file) in created { self.rows.insert(*rec, Row { file: file.clone(), title: String::new(), props: HashMap::new(), has_body: false }); }
        for (from, to) in renamed { for r in self.rows.values_mut() { if r.file == *from { r.file = to.clone() } } }
        self.rows.retain(|id, _| t.record(*id).is_some());
        for (id, row) in self.rows.iter_mut() {
            let Some(r) = t.record(*id) else { continue };
            row.props = written(t, &base.locked, &self.raw, r);
            if let Value::Text(s) = r.get(self.title) { row.title = s.trim().to_string() }
        }
        self.cols = t.fields[1..].iter().map(|f| (f.id, f.name.clone())).collect();
    }
}

pub fn views_json(base: &Base, table: TableId) -> String {
    let Some(t) = base.table(table) else { return String::new() };
    let views: Vec<serde_json::Value> = t.views.iter().map(|v| serde_json::json!({ "id": v.id, "name": v.name, "kind": v.kind, "opts": v.opts })).collect();
    let cols: BTreeMap<String, &str> = t.fields.iter().enumerate().map(|(i, f)| (f.id.to_string(), if i == 0 { "\u{0}title" } else { f.name.as_str() })).collect();
    serde_json::json!({ "views": views, "cols": cols }).to_string()
}

fn views_from(j: &str, title: FieldId, by_key: &HashMap<&str, FieldId>) -> Vec<View> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(j) else { return vec![] };
    let mut moved: HashMap<FieldId, FieldId> = HashMap::new();
    if let Some(cols) = v.get("cols").and_then(|c| c.as_object()) {
        for (id, key) in cols {
            let (Ok(old), Some(key)) = (id.parse::<u64>(), key.as_str()) else { continue };
            let new = if key == "\u{0}title" { Some(title) } else { by_key.get(key).copied() };
            if let Some(n) = new && n != old { moved.insert(old, n); }
        }
    }
    v.get("views").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|x| {
        let mut opts: ViewOpts = serde_json::from_value(x.get("opts")?.clone()).ok()?;
        ops::rename_fields(&mut opts, &moved);
        Some(View { id: x.get("id")?.as_u64()?, name: x.get("name")?.as_str()?.to_string(), kind: serde_json::from_value(x.get("kind")?.clone()).unwrap_or_default(), opts })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp { fn path(&self) -> &Path { &self.0 } }
    impl Drop for Tmp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    fn dir(files: &[(&str, &str)]) -> Tmp {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("omn-folder-table-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for (n, t) in files { std::fs::write(d.join(n), t).unwrap() }
        Tmp(d)
    }

    fn col(base: &Base, name: &str) -> FieldId { base.tables[0].field_named(name).unwrap().id }
    fn rec(base: &Base, f: &Folder, file: &str) -> RecId { base.tables[0].records.iter().find(|r| f.rows[&r.id].file == file).unwrap().id }

    fn write(f: &mut Folder, doc: &mut Doc) -> Vec<Change> {
        let changes = plan(f, &doc.base, &doc.dirty);
        for c in &changes { if let Change::Props { file, renames, sets } = c { apply(file, renames, sets).unwrap(); } }
        f.settle(&doc.base, &[], &[]);
        doc.dirty = Dirty::default();
        changes
    }

    #[test]
    fn folder_table_reads_edits_undoes_and_preserves_untouched_files() {
        let d = dir(&[
            ("三体.md", "---\n# 读书\ntags:\n  - 科幻\n评分: 5\n读完: true\n日期: 2026-12-01\n---\n\n正文\n"),
            ("活着.md", "---\ntags: [小说]\n评分: 4.5\n---\n正文\n"),
            ("没有属性.md", "正文\n"),
            ("图片.png", "x"),
            (".隐藏.md", "x"),
            ("周报.xml", "<title>周报</title>\n<properties>\n  <property name=\"状态\">草稿</property>\n</properties>\n<p>正文</p>\n"),
        ]);
        let (base, mut f) = load(d.path(), "读书", None).unwrap();
        let t0 = &base.tables[0];
        assert_eq!(t0.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["标题", "tags", "评分", "读完", "日期", "状态"]);
        assert_eq!(t0.fields.iter().map(|f| f.ty).collect::<Vec<_>>(), [FieldType::Text, FieldType::MultiSelect, FieldType::Number, FieldType::Checkbox, FieldType::Date, FieldType::Text]);
        assert_eq!(t0.records.len(), 4);
        assert_eq!(t0.field(col(&base, "tags")).unwrap().opts.options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["科幻", "小说"]);
        let (again, f2) = load(d.path(), "读书", None).unwrap();
        assert_eq!(again.tables[0].fields.iter().map(|f| f.id).collect::<Vec<_>>(), t0.fields.iter().map(|f| f.id).collect::<Vec<_>>());
        assert_eq!(rec(&again, &f2, "活着.md"), rec(&base, &f, "活着.md"));

        let mut doc = Doc::new(base);
        let t = f.table;
        let (sti, _hz, none, zb) = (rec(&doc.base, &f, "三体.md"), rec(&doc.base, &f, "活着.md"), rec(&doc.base, &f, "没有属性.md"), rec(&doc.base, &f, "周报.xml"));
        let (score, tags, done, status) = (col(&doc.base, "评分"), col(&doc.base, "tags"), col(&doc.base, "读完"), col(&doc.base, "状态"));
        let note = doc.add_field(t, None, "备注", FieldType::Text, FieldOpts::default()).unwrap();
        doc.set_cells(t, vec![(none, note, Value::Text("x".into()))]);
        doc.set_cells(t, vec![(none, note, Value::Empty), (none, done, Value::Bool(false))]);
        write(&mut f, &mut doc);
        assert_eq!(std::fs::read_to_string(d.path().join("没有属性.md")).unwrap(), "正文\n");

        let mut fl = doc.base.tables[0].field(tags).unwrap().clone();
        for o in &mut fl.opts.options { if o.name == "小说" { o.name = "长篇".into() } }
        doc.change_field(t, fl);
        doc.set_cells(t, vec![(sti, score, Value::Number(4.)), (none, score, Value::Number(3.5)), (zb, status, Value::Text("定稿".into()))]);
        write(&mut f, &mut doc);
        assert_eq!(std::fs::read_to_string(d.path().join("活着.md")).unwrap(), "---\ntags:\n  - 长篇\n评分: 4.5\n---\n正文\n");
        assert_eq!(std::fs::read_to_string(d.path().join("没有属性.md")).unwrap(), "---\n评分: 3.5\n---\n正文\n");
        assert_eq!(crate::docxml::parse(&std::fs::read_to_string(d.path().join("周报.xml")).unwrap()).unwrap().props.as_deref(), Some("状态: 定稿\n"));

        let mut renamed = doc.base.tables[0].field(score).unwrap().clone();
        renamed.name = "得分".into();
        doc.change_field(t, renamed);
        doc.remove_fields(t, &[tags]);
        write(&mut f, &mut doc);
        assert!(std::fs::read_to_string(d.path().join("三体.md")).unwrap().contains("得分: 4") && !std::fs::read_to_string(d.path().join("三体.md")).unwrap().contains("tags:"));
        assert!(doc.undo());
        write(&mut f, &mut doc);
        assert!(std::fs::read_to_string(d.path().join("三体.md")).unwrap().contains("tags:"));
        assert!(doc.undo());
        write(&mut f, &mut doc);
        assert!(std::fs::read_to_string(d.path().join("三体.md")).unwrap().contains("评分: 4"));
        doc.set_cells(t, vec![(none, col(&doc.base, "评分"), Value::Empty)]);
        write(&mut f, &mut doc);
        assert_eq!(std::fs::read_to_string(d.path().join("没有属性.md")).unwrap(), "正文\n");

        let files: [(&str, &str); 5] = [
            ("引号.md", "---\n# 读书清单\ntitle: \"三体\"\naliases: ['ST', \"三体\"]\ntags: [科幻, 小说]   # 流式\n评分: 5\ncreated: 2026-12-01T09:30\n---\n正文\n"),
            ("嵌套.md", "---\nauthor:\n  name: 刘慈欣\n  born: 1963\n评分: 4\n---\n\n正文\n"),
            ("回车.md", "---\r\n评分: 3\r\n状态: 在读\r\n---\r\n\r\n正文\r\n"),
            ("字节序.md", "\u{feff}---\n评分: 2\n---\n正文\n"),
            ("空.md", ""),
        ];
        let d2 = dir(&files);
        let (base, mut f) = load(d2.path(), "库", None).unwrap();
        let mut doc = Doc::new(base);
        let (t, v, score) = (f.table, doc.base.tables[0].views[0].id, col(&doc.base, "评分"));
        doc.edit_view(t, v, |v| { v.opts.sorts.push(SortBy { field: score, desc: false }); v.opts.widths.insert(score, 200.); });
        assert!(write(&mut f, &mut doc).is_empty());
        for (n, text) in files { assert_eq!(std::fs::read(d2.path().join(n)).unwrap(), text.as_bytes(), "{n}"); }
        let (hui, bom) = (rec(&doc.base, &f, "回车.md"), rec(&doc.base, &f, "字节序.md"));
        doc.set_cells(t, vec![(hui, score, Value::Number(5.)), (bom, score, Value::Number(1.))]);
        write(&mut f, &mut doc);
        assert_eq!(std::fs::read_to_string(d2.path().join("回车.md")).unwrap(), "---\r\n评分: 5\r\n状态: 在读\r\n---\r\n\r\n正文\r\n");
        assert_eq!(std::fs::read_to_string(d2.path().join("字节序.md")).unwrap(), "\u{feff}---\n评分: 1\n---\n正文\n");
        for (n, text) in files.iter().filter(|(n, _)| !["回车.md", "字节序.md"].contains(n)) { assert_eq!(std::fs::read(d2.path().join(n)).unwrap(), text.as_bytes(), "{n}"); }
    }

    #[test]
    fn folder_row_planning_type_locks_cache_and_view_persistence() {
        let d = dir(&[("一.md", "---\n评分: 5\n状态: 在读\n作者:\n  名: 刘慈欣\n---\n"), ("二.md", "---\n评分: 4\n作者: 余华\n---\n"), ("三.md", "---\n评分: \"很好\"\n作者: 钱锺书\n---\n")]);
        let (base, mut f) = load(d.path(), "书", None).unwrap();
        let (score, author, status) = (col(&base, "评分"), col(&base, "作者"), col(&base, "状态"));
        assert_eq!((base.tables[0].field(score).unwrap().ty, base.tables[0].field(author).unwrap().ty), (FieldType::Number, FieldType::Text));
        let (one, three) = (rec(&base, &f, "一.md"), rec(&base, &f, "三.md"));
        assert!(base.locked.contains(&(three, score)) && base.locked.contains(&(one, author)));

        let mut doc = Doc::new(base);
        let (t, v) = (f.table, doc.base.tables[0].views[0].id);
        assert!(!doc.set_cells(t, vec![(three, score, Value::Number(1.))]));
        let before = doc.base.tables[0].record(one).unwrap().get(author).clone();
        doc.paste(t, &[one], &[author], &[vec!["大刘".into()]]);
        assert_eq!(doc.base.tables[0].record(one).unwrap().get(author), &before);

        doc.edit_view(t, v, |v| { v.opts.sorts.push(SortBy { field: score, desc: true }); v.opts.widths.insert(score, 180.5); });
        let j = views_json(&doc.base, t);
        let (again, _) = load(d.path(), "书", Some(&j)).unwrap();
        assert_eq!(again.tables[0].views[0].opts.sorts, [SortBy { field: score, desc: true }]);

        doc.set_cells(t, vec![(one, f.title, Value::Text("壹".into()))]);
        let new = doc.add_records(t, None, 1, &[])[0];
        doc.set_cells(t, vec![(new, f.title, Value::Text("新".into())), (new, status, Value::Text("想读".into()))]);
        let changes = plan(&f, &doc.base, &doc.dirty);
        assert!(changes.contains(&Change::Rename { file: d.path().join("一.md"), title: "壹".into() }));
        assert!(changes.contains(&Change::Create { rec: new, title: "新".into(), sets: vec![("状态".into(), PV::Text("想读".into()))] }));
        assert_eq!(new_page(&[("状态".into(), PV::Text("想读".into()))]), "---\n状态: 想读\n---\n");
        doc.remove_records(t, &[one]);
        assert!(plan(&f, &doc.base, &doc.dirty).contains(&Change::Trash { rec: one, file: d.path().join("一.md") }));

        let mut text = doc.base.tables[0].field(score).unwrap().clone();
        text.ty = FieldType::Text;
        doc.change_field(t, text);
        write(&mut f, &mut doc);
        assert_eq!(std::fs::read_to_string(d.path().join("三.md")).unwrap(), "---\n评分: \"很好\"\n作者: 钱锺书\n---\n");
        assert!(std::fs::read_to_string(d.path().join("二.md")).unwrap().contains("评分: \"4\""));

        let d2 = dir(&[("一.md", "---\n评分: 5\n---\n"), ("二.md", "---\n评分: 4\n---\n")]);
        let ago = |f: &str, s: u64| std::fs::File::options().write(true).open(d2.path().join(f)).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(s)).unwrap();
        ago("一.md", 60); ago("二.md", 60);
        let mut cache = Cache::default();
        let n = std::sync::atomic::AtomicUsize::new(0);
        load_with(d2.path(), "库", None, &mut cache, &n).unwrap();
        assert_eq!(n.load(std::sync::atomic::Ordering::Relaxed), 2);
        cache.0.get_mut("二.md").unwrap().2 = "评分: 9\n".into();
        std::fs::write(d2.path().join("一.md"), "---\n评分: 6\n---\n").unwrap();
        let (base, f) = load_with(d2.path(), "库", None, &mut cache, &n).unwrap();
        let score = col(&base, "评分");
        assert_eq!((base.tables[0].record(rec(&base, &f, "一.md")).unwrap().get(score), base.tables[0].record(rec(&base, &f, "二.md")).unwrap().get(score)), (&Value::Number(6.), &Value::Number(9.)));
        std::fs::write(d2.path().join("三.md"), "---\n新增: 某\n评分: 3\n---\n").unwrap();
        let (more, _) = load(d2.path(), "库", Some(&j)).unwrap();
        assert_eq!((more.tables[0].views[0].opts.sorts.as_slice(), more.tables[0].views[0].opts.widths.get(&col(&more, "评分"))), (&[SortBy { field: col(&more, "评分"), desc: true }][..], Some(&180.5)));
    }

    #[test]
    fn folder_db_body_round_trip_preserves_props_and_lazy_emptiness() {
        let d = dir(&[
            ("note.md", "\u{feff}---\ntags: [rust]\nrating: 5\n---\n\nInitial body.\n"),
            ("blank.md", "---\nstatus: todo\n---\n"),
            ("doc.xml", "<title>Spec</title>\n<properties>\n  <property name=\"owner\">Alice</property>\n</properties>\n<p></p>\n"),
        ]);
        let (base, f) = load(d.path(), "Docs", None).unwrap();
        let note_id = rec(&base, &f, "note.md");
        let blank_id = rec(&base, &f, "blank.md");
        let xml_id = rec(&base, &f, "doc.xml");
        assert!(f.rows[&note_id].has_body);
        assert!(!f.rows[&blank_id].has_body);
        assert!(!f.rows[&xml_id].has_body);

        let md_path = d.path().join("note.md");
        let blank_path = d.path().join("blank.md");
        let xml_path = d.path().join("doc.xml");

        assert!(read_page_body(&blank_path).unwrap().is_none());
        assert!(!write_page_body(&blank_path, None).unwrap());
        assert_eq!(std::fs::read_to_string(&blank_path).unwrap(), "---\nstatus: todo\n---\n");

        let before_md = read_page_body(&md_path).unwrap().unwrap();
        assert!(body_plain_text(&before_md).contains("Initial body."));
        assert!(write_page_body(&md_path, Some("<title></title><p>Updated <b>markdown</b> body</p>")).unwrap());
        let saved_md = std::fs::read_to_string(&md_path).unwrap();
        assert!(saved_md.starts_with("\u{feff}---\ntags: [rust]\nrating: 5\n---\n"));
        assert!(saved_md.contains("Updated **markdown** body"));
        assert!(write_page_body(&md_path, Some("   ")).unwrap());
        let cleared_md = std::fs::read_to_string(&md_path).unwrap();
        assert!(cleared_md.starts_with("\u{feff}---\ntags: [rust]\nrating: 5\n---\n"));
        assert!(read_page_body(&md_path).unwrap().is_none());

        assert!(read_page_body(&xml_path).unwrap().is_none());
        assert!(write_page_body(&xml_path, Some("<title></title><p>XML body line</p>")).unwrap());
        let parsed_xml = crate::docxml::parse(&std::fs::read_to_string(&xml_path).unwrap()).unwrap();
        assert_eq!(parsed_xml.title.text, "Spec");
        assert_eq!(parsed_xml.props.as_deref(), Some("owner: Alice\n"));
        assert_eq!(parsed_xml.plain_text(), "XML body line");
        let read_back = read_page_body(&xml_path).unwrap().unwrap();
        assert_eq!(body_plain_text(&read_back), "XML body line");
        assert!(write_page_body(&xml_path, None).unwrap());
        assert!(read_page_body(&xml_path).unwrap().is_none());
        let cleared_xml = crate::docxml::parse(&std::fs::read_to_string(&xml_path).unwrap()).unwrap();
        assert_eq!(cleared_xml.title.text, "Spec");
        assert_eq!(cleared_xml.props.as_deref(), Some("owner: Alice\n"));
    }

    #[test]
    fn folder_db_refuses_mutating_encrypted_and_locked_files() {
        let enc_raw = format!(
            "{}\n{{\"v\":1,\"alg\":\"xchacha20poly1305\"}}\nSECRET_PAYLOAD\n",
            crate::doc_crypto::ENVELOPE_MAGIC_LINE
        );
        let d = dir(&[
            ("secret.md", &enc_raw),
            ("locked.md", "---\nstatus: keep\n---\n\nLocked body\n"),
        ]);
        let secret_path = d.path().join("secret.md");
        let locked_path = d.path().join("locked.md");
        crate::lock::set_lock_flag(&locked_path, true).unwrap();

        assert!(write_page_body(&secret_path, Some("<title></title><p>clobber</p>")).is_err());
        assert!(write_page_body(&locked_path, Some("<title></title><p>clobber</p>")).is_err());
        assert_eq!(std::fs::read_to_string(&secret_path).unwrap(), enc_raw);
        assert!(std::fs::read_to_string(&locked_path).unwrap().contains("Locked body"));

        assert!(apply(&secret_path, &[], &[("status".into(), Some(PV::Text("pwn".into())))]).is_err());
        assert!(apply(&locked_path, &[], &[("status".into(), Some(PV::Text("pwn".into())))]).is_err());
        assert_eq!(std::fs::read_to_string(&secret_path).unwrap(), enc_raw);
        assert!(std::fs::read_to_string(&locked_path).unwrap().contains("status: keep"));
        let _ = crate::lock::set_lock_flag(&locked_path, false);
    }
}
