use super::csv::safe_name;
use super::field;
use super::model::*;
use super::ops::Dirty;
use anyhow::{Context, Result, bail};
use rusqlite::types::{ToSqlOutput, Value as Sql, ValueRef};
use rusqlite::{Connection, OpenFlags, Statement, TransactionBehavior, params, params_from_iter};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const FORMAT: u32 = 2;

const README: &str = "\
Oh My Notes 数据库文件。其中每张表就是一张同名的 SQL 表，列名就是字段名，值就是界面上看到的内容。
- 每张表开头的七列：`id` 是记录的编号（主键），一个随机整数（小于 2^53）；`_order` 是手动排序的排序键，按字符串比较从小到大就是行的顺序（相同时按 id）；`_created_at`、`_updated_at` 是这条记录的创建、最后修改时间，UTC 的 ISO 8601，如 2027-01-15T00:02:03.123Z（也认 2027-01-15 08:02:03+08:00 这样带时区的写法，不带时区按 UTC）；`_created_by`、`_updated_by` 是谁建的、谁最后改的（`user` 是在 Oh My Notes 里改的，`agent:名字` 是 Agent 写的），空表示不知道；`_auto` 是自动编号。
- 表、字段、视图、选项的 id 也是随机整数，整个文件里不重复；新加的行不填 id 和 `_order` 也行，Oh My Notes 读到时补上，排在最后；时间不填就按现在算，`_auto` 不填就发新号。
- 单选存选项名；多选、人员存选项名的 JSON 数组；关联存对方表记录 id 的 JSON 数组；附件存 {path, name} 的 JSON 数组；笔记存那篇笔记相对这个文件所在文件夹的路径（如 `三体.xml`、`../别处/笔记.xml`）；日期是 2026-11-17 或 2026-11-17 09:30；复选框是 1 / 0；空格子是 NULL。
- `_fields` 里 type 为 formula、lookup、auto_number、created_time、modified_time 的列是算出来的，直接改会被覆盖。
- 别的列可以直接改，也可以加行、删行、加列、加表：Oh My Notes 下次读取时照单全收，没见过的选项名会加进选项。
- 选项的颜色、数字和日期的显示格式、公式、是否唯一键（`unique`，只是标记，不阻止重复）在 `_fields.options`；视图（筛选、排序、分组、列宽等）在 `_views.config`；表的顺序在 `_tables`。

An Oh My Notes database file. Each of its tables is a SQL table of the same name; its columns are the fields and its values are what the app shows.
- Seven leading columns: `id` is the record's id (primary key), a random integer below 2^53; `_order` is its sort key in manual order: the rows sorted by it as strings are in order (equal keys by id); `_created_at` and `_updated_at` are when the record was made and last changed, UTC ISO 8601 such as 2027-01-15T00:02:03.123Z (2027-01-15 08:02:03+08:00, with an offset, reads too; no zone means UTC); `_created_by` and `_updated_by` say who made it and who changed it last (`user`: in Oh My Notes; `agent:<name>`: an agent), empty when not known; `_auto` is its auto number.
- Table, field, view and option ids are random integers too, each used once in the file. A row added without an id or `_order` is fine: Oh My Notes fills them in when it reads it, and puts the row last; with no times it is taken as made now, with no `_auto` it gets a new number.
- A single select holds the option's name; multi selects and people hold a JSON array of names; links hold a JSON array of the other table's record ids; attachments hold a JSON array of {path, name}; a note holds the path of its note relative to the folder this file is in (`三体.xml`, `../elsewhere/note.xml`); dates read 2026-11-17 or 2026-11-17 09:30; checkboxes are 1 / 0; an empty cell is NULL.
- Columns whose `_fields.type` is formula, lookup, auto_number, created_time or modified_time are computed: edits to them are overwritten.
- Every other column can be edited directly, and rows, columns and tables added or removed: Oh My Notes takes it all in the next time it reads the file, adding option names it has not seen.
- Option colours, number and date formats, formulas and whether a field is a unique key (`unique`: a mark, duplicates are not refused) are in `_fields.options`; views (filter, sort, group, widths…) in `_views.config`; the order of tables in `_tables`.";

pub const fn available() -> bool { true }

pub fn has_active_wal_or_journal(path: &Path) -> bool {
    ["-wal", "-journal"].iter().any(|suf| {
        let mut s = path.as_os_str().to_os_string();
        s.push(suf);
        Path::new(&s).metadata().is_ok_and(|m| m.len() > 0)
    })
}

pub fn checkpoint_or_snapshot_sqlite(path: &Path, snapshot_dir: &Path) -> Result<Option<std::path::PathBuf>> {
    if !has_active_wal_or_journal(path) {
        return Ok(None);
    }
    let wait = if cfg!(test) { std::time::Duration::from_millis(150) } else { std::time::Duration::from_secs(2) };
    let mut checkpoint_clean = false;
    crate::writers::unrecorded(|| {
        if let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
            let _ = conn.busy_timeout(wait);
            if let Ok((busy, log, checkpointed)) = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            }) {
                checkpoint_clean = busy == 0 && (log <= 0 || checkpointed >= log);
            }
        }
    });
    if checkpoint_clean && !has_active_wal_or_journal(path) {
        return Ok(None);
    }
    std::fs::create_dir_all(snapshot_dir)
        .with_context(|| format!("create sqlite snapshot dir {}", snapshot_dir.display()))?;
    let tmp = snapshot_dir.join(format!("omn-sql-snap-{}-{}.sqlite", std::process::id(), uuid::Uuid::new_v4()));
    let res = (|| -> Result<()> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| format!("open sqlite {} for consistent snapshot", path.display()))?;
        let _ = conn.busy_timeout(wait);
        conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()])
            .with_context(|| format!("snapshot sqlite {} with active WAL", path.display()))?;
        Ok(())
    })();
    match res {
        Ok(()) if tmp.is_file() => Ok(Some(tmp)),
        Ok(()) => {
            let _ = std::fs::remove_file(&tmp);
            bail!("sqlite snapshot missing for {} with active WAL", path.display());
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn checkpoint_wal_dir(root: &Path) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() { continue; }
            let path = entry.path();
            if ft.is_dir() {
                let name = entry.file_name();
                let n = name.to_string_lossy();
                if n == ".git" || (dir.file_name().is_some_and(|p| p == crate::store::INTERNAL) && matches!(n.as_ref(), "local" | "cache")) {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() {
                let name = entry.file_name();
                let n = name.to_string_lossy();
                let Some(base_name) = n.strip_suffix("-wal") else { continue };
                let db = dir.join(base_name);
                if !db.is_file() { continue; }
                crate::writers::unrecorded(|| {
                    if let Ok(conn) = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX) {
                        let _ = conn.busy_timeout(std::time::Duration::from_secs(2));
                        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                    }
                });
            }
        }
    }
}

fn remove_sidecars(path: &Path) {
    let base = path.as_os_str();
    for ext in ["-journal", "-wal", "-shm"] {
        let mut side = base.to_os_string();
        side.push(ext);
        let _ = std::fs::remove_file(side);
    }
}

fn cleanup_sqlite_file(path: &Path) {
    let _ = std::fs::remove_file(path);
    remove_sidecars(path);
}

pub fn create(path: &Path, base: &Base) -> Result<()> {
    if path.exists() { bail!("{} already exists", path.display()); }
    if let Some(dir) = path.parent() && !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut rnd = [0u8; 8];
    let _ = getrandom::fill(&mut rnd);
    let suffix = u64::from_le_bytes(rnd);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("table.sqlite");
    let tmp = path.with_file_name(format!("{file_name}.tmp.{}.{suffix:016x}", std::process::id()));
    let done = (|| -> Result<()> {
        {
            let mut conn = open(&tmp, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
            let tx = conn.transaction()?;
            write(&tx, base, None)?;
            tx.commit()?;
        }
        if path.exists() { bail!("{} already exists", path.display()); }
        remove_sidecars(path);
        std::fs::rename(&tmp, path).with_context(|| format!("renaming {} to {}", tmp.display(), path.display()))?;
        Ok(())
    })();
    if done.is_err() {
        cleanup_sqlite_file(&tmp);
    } else {
        wrote(path);
    }
    done
}

fn wrote(path: &Path) { crate::writers::saw(crate::writers::Op::Write(path.to_path_buf())) }

pub fn save(path: &Path, base: &Base, dirty: &Dirty) -> Result<()> {
    if dirty.is_clean() { return Ok(()); }
    let mut conn = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    write(&tx, base, Some(dirty))?;
    tx.commit()?;
    wrote(path);
    Ok(())
}

pub fn stamp(path: &Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    use std::io::Read;
    let meta = std::fs::metadata(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    meta.len().hash(&mut h);
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).hash(&mut h);
    let mut head = [0u8; 100];
    if let Ok(mut f) = std::fs::File::open(path) { let n = f.read(&mut head).unwrap_or(0); head[..n].hash(&mut h); }
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    if let Ok(wm) = std::fs::metadata(Path::new(&wal)) {
        true.hash(&mut h);
        wm.len().hash(&mut h);
        wm.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).hash(&mut h);
    } else {
        false.hash(&mut h);
    }
    Some(h.finish())
}

pub fn is_table_file(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 16];
    let sqlite = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0";
    if !sqlite { return false }
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return false };
    conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('_tables', '_fields', '_views', '_meta')", [], |r| r.get::<_, i64>(0)).is_ok_and(|n| n == 4)
}

fn open(path: &Path, flags: OpenFlags) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX).with_context(|| format!("opening {}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    let _ = conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=OFF;");
    Ok(conn)
}

fn q(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }

fn tables(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY rowid")?.query_map([], |r| r.get(0))?.collect()
}

fn user_table(n: &str) -> bool { !n.starts_with('_') && !n.to_ascii_lowercase().starts_with("sqlite_") }

fn grid(conn: &Connection, sql: &str) -> Vec<Vec<Sql>> {
    let Ok(mut stmt) = conn.prepare(sql) else { return vec![] };
    let n = stmt.column_count();
    let Ok(rows) = stmt.query_map([], |r| (0..n).map(|i| r.get::<_, Sql>(i)).collect::<rusqlite::Result<Vec<_>>>()) else { return vec![] };
    rows.filter_map(|r| r.ok()).collect()
}

fn int(v: &Sql) -> Option<i64> {
    match v { Sql::Integer(i) => Some(*i), Sql::Real(x) => Some(*x as i64), Sql::Text(s) => s.trim().parse().ok(), _ => None }
}

fn int_ref(v: ValueRef<'_>) -> Option<i64> {
    match v {
        ValueRef::Integer(i) => Some(i),
        ValueRef::Real(x) => Some(x as i64),
        ValueRef::Text(b) => std::str::from_utf8(b).ok()?.trim().parse().ok(),
        _ => None,
    }
}

fn text(v: &Sql) -> String {
    match v { Sql::Text(s) => s.clone(), Sql::Integer(i) => i.to_string(), Sql::Real(x) => field::plain_number(*x), Sql::Blob(b) => String::from_utf8_lossy(b).into_owned(), Sql::Null => String::new() }
}

fn sql_names<'a>(names: impl Iterator<Item = &'a str>, fallback: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for n in names { let n = safe_name(n, fallback, |x| out.iter().any(|o| o.eq_ignore_ascii_case(x))); out.push(n); }
    out
}

fn table_names(base: &Base) -> Vec<String> { sql_names(base.tables.iter().map(|t| t.name.as_str()), "数据表") }
fn column_names(t: &Table) -> Vec<String> { sql_names(t.fields.iter().map(|f| f.name.as_str()), "字段") }

fn decl(ty: FieldType) -> &'static str {
    match ty {
        FieldType::Formula | FieldType::Lookup => "",
        FieldType::Rating | FieldType::AutoNumber | FieldType::Checkbox => " INTEGER",
        t if t.numeric() => " NUMERIC",
        _ => " TEXT",
    }
}

fn number(n: f64) -> Sql {
    if n.is_nan() { Sql::Null } else if n == n.trunc() && n.abs() < 9e15 { Sql::Integer(n as i64) } else { Sql::Real(n) }
}

const DATES: std::ops::RangeInclusive<i64> = -30_610_224_000_000..=253_402_300_799_999;

fn date_text(ms: i64) -> String {
    let sub = ms.rem_euclid(60_000);
    if sub == 0 { return field::iso(ms, false); }
    let s = format!("{}:{:02}", field::iso(ms - sub, true), sub / 1000);
    if sub % 1000 == 0 { s } else { format!("{s}.{:03}", sub % 1000) }
}

fn text_date(s: &str) -> Option<i64> {
    let Some(ms) = field::parse_date(s) else { return s.trim().parse().ok() };
    let secs = s.trim().split_once([' ', 'T']).and_then(|(_, t)| t.trim().trim_end_matches('Z').split(':').nth(2)).and_then(|x| x.parse::<f64>().ok());
    Some(ms + secs.filter(|x| (0.0..60.).contains(x)).map_or(0, |x| (x * 1000.).round() as i64))
}

fn date(ms: i64) -> Sql { if DATES.contains(&ms) { Sql::Text(date_text(ms)) } else { Sql::Integer(ms) } }

fn json(v: &Value) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        Value::Number(n) => match number(*n) { Sql::Integer(i) => i.into(), _ => serde_json::Number::from_f64(*n).map_or(J::Null, J::Number) },
        Value::Bool(b) => (*b as i64).into(),
        Value::Date(ms) => match date(*ms) { Sql::Text(s) => s.into(), _ => (*ms).into() },
        Value::Text(s) | Value::Error(s) => s.as_str().into(),
        Value::List(vs) => J::Array(vs.iter().map(json).collect()),
        Value::Empty | Value::Select(_) | Value::Links(_) | Value::Files(_) => J::Null,
    }
}

fn cell<'a>(f: &'a Field, v: &'a Value) -> ToSqlOutput<'a> {
    let text = |s: &'a str| ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes()));
    let owned = |s: String| ToSqlOutput::Owned(Sql::Text(s));
    match v {
        Value::Empty if f.ty == FieldType::Checkbox => ToSqlOutput::Owned(Sql::Integer(0)),
        Value::Bool(b) => ToSqlOutput::Owned(Sql::Integer(*b as i64)),
        v if v.is_empty() => ToSqlOutput::Owned(Sql::Null),
        Value::Empty => ToSqlOutput::Owned(Sql::Null),
        Value::Text(s) | Value::Error(s) => text(s),
        Value::Number(n) => ToSqlOutput::Owned(number(*n)),
        Value::Date(ms) => ToSqlOutput::Owned(date(*ms)),
        Value::Select(ids) => {
            let names: Vec<&'a str> = ids.iter().filter_map(|id| f.option(*id)).map(|o| o.name.as_str()).collect();
            match names[..] {
                [] => ToSqlOutput::Owned(Sql::Null),
                [n] if f.ty == FieldType::SingleSelect && !n.starts_with('[') => text(n),
                _ => owned(serde_json::to_string(&names).unwrap_or_default()),
            }
        }
        Value::Links(ids) => owned(serde_json::to_string(ids).unwrap_or_default()),
        Value::Files(fs) => owned(serde_json::to_string(fs).unwrap_or_default()),
        Value::List(_) => owned(json(v).to_string()),
    }
}

const SYSTEM: [(&str, &str); 7] = [("id", "INTEGER PRIMARY KEY"), ("_order", "TEXT"), ("_created_at", "TEXT"), ("_updated_at", "TEXT"), ("_created_by", "TEXT"), ("_updated_by", "TEXT"), ("_auto", "INTEGER")];

fn insert_sql(name: &str, fields: usize) -> String { format!("INSERT OR REPLACE INTO {} VALUES (?{})", q(name), ", ?".repeat(SYSTEM.len() - 1 + fields)) }

fn zone() -> i64 { crate::time::local_offset() * 1000 }

fn put(stmt: &mut Statement, t: &Table, r: &Record, zone: i64) -> rusqlite::Result<()> {
    let by = |b: &Option<String>| b.clone().map_or(Sql::Null, Sql::Text);
    let head = [Sql::Integer(r.id as i64), Sql::Text(r.ord.clone()), Sql::Text(field::iso_utc(r.created - zone)), Sql::Text(field::iso_utc(r.modified - zone)),
        by(&r.created_by), by(&r.updated_by), Sql::Integer(r.auto.min(i64::MAX as u64) as i64)].map(ToSqlOutput::Owned);
    stmt.execute(params_from_iter(head.into_iter().chain(t.fields.iter().map(|f| cell(f, r.get(f.id))))))?;
    Ok(())
}

#[cfg(test)]
thread_local! { static WHOLE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn write_table(conn: &Connection, t: &Table, name: &str) -> Result<()> {
    #[cfg(test)]
    WHOLE.with(|w| w.set(w.get() + 1));
    let n = q(name);
    let head: Vec<String> = SYSTEM.iter().map(|(c, decl)| format!("{} {decl}", q(c))).collect();
    let mut sql = format!("DROP TABLE IF EXISTS {n}; CREATE TABLE {n} ({}", head.join(", "));
    for (f, c) in t.fields.iter().zip(column_names(t)) { sql.push_str(&format!(", {}{}", q(&c), decl(f.ty))); }
    sql.push_str(");");
    conn.execute_batch(&sql)?;
    let mut stmt = conn.prepare(&insert_sql(name, t.fields.len()))?;
    let zone = zone();
    for r in &t.records { put(&mut stmt, t, r, zone)?; }
    Ok(())
}

fn table_schema_matches(conn: &Connection, t: &Table, name: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({})", q(name))) else { return false };
    let Ok(mut rows) = stmt.query([]) else { return false };
    let expected_cols = column_names(t);
    let mut idx = 0usize;
    let total = SYSTEM.len() + expected_cols.len();
    while let Ok(Some(row)) = rows.next() {
        if idx >= total { return false; }
        let Ok(ValueRef::Text(col_b)) = row.get_ref(1) else { return false };
        let Ok(col_name) = std::str::from_utf8(col_b) else { return false };
        if idx < SYSTEM.len() {
            if col_name != SYSTEM[idx].0 { return false; }
            if idx >= 1 {
                let Ok(ValueRef::Text(ty_b)) = row.get_ref(2) else { return false };
                let Ok(ty_name) = std::str::from_utf8(ty_b) else { return false };
                if !ty_name.eq_ignore_ascii_case(SYSTEM[idx].1) { return false; }
            }
        } else if col_name != expected_cols[idx - SYSTEM.len()] {
            return false;
        }
        idx += 1;
    }
    idx == total
}

fn patch(conn: &Connection, t: &Table, name: &str, dirty: &Dirty) -> Result<u64> {
    let gone = dirty.removed.get(&t.id).filter(|g| !g.is_empty());
    let rows = dirty.rows.get(&t.id).filter(|r| !r.is_empty());
    if gone.is_none() && rows.is_none() {
        return Ok(t.next_auto);
    }
    let n = q(name);
    if let Some(gone) = gone {
        let mut stmt = conn.prepare(&format!("DELETE FROM {n} WHERE \"id\" = ?"))?;
        for id in gone { stmt.execute([*id as i64])?; }
    }
    if let Some(rows) = rows {
        let mut stmt = conn.prepare(&insert_sql(name, t.fields.len()))?;
        let zone = zone();
        if rows.len() <= 8 {
            for id in rows {
                if let Some(rec) = t.records.iter().find(|r| r.id == *id) {
                    put(&mut stmt, t, rec, zone)?;
                }
            }
        } else {
            let mut index = FxHashMap::with_capacity_and_hasher(t.records.len(), Default::default());
            for (i, r) in t.records.iter().enumerate() { index.insert(r.id, i); }
            for id in rows {
                if let Some(&i) = index.get(id) {
                    put(&mut stmt, t, &t.records[i], zone)?;
                }
            }
        }
    }
    let count: i64 = conn.query_row(&format!("SELECT count(*) FROM {n}"), [], |r| r.get(0))?;
    if count as usize != t.records.len() {
        let max_auto: i64 = conn.query_row(&format!("SELECT COALESCE(MAX(\"_auto\"), 0) FROM {n}"), [], |r| r.get(0))?;
        return Ok(t.next_auto.max(max_auto.max(0) as u64 + 1));
    }
    Ok(t.next_auto)
}

fn view_config(o: &ViewOpts) -> String {
    serde_json::to_string(o).unwrap_or_default()
}

fn write_meta(conn: &Connection, base: &Base, names: &[String], next_autos: &[u64]) -> Result<()> {
    conn.execute_batch("
        DROP TABLE IF EXISTS _tables; DROP TABLE IF EXISTS _fields; DROP TABLE IF EXISTS _views; DROP TABLE IF EXISTS _meta;
        CREATE TABLE _tables (id INTEGER PRIMARY KEY, name TEXT, position INTEGER, next_auto INTEGER);
        CREATE TABLE _fields (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, options TEXT, description TEXT);
        CREATE TABLE _views (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, config TEXT);
        CREATE TABLE _meta (key TEXT PRIMARY KEY, value TEXT);")?;
    let mut table = conn.prepare("INSERT OR REPLACE INTO _tables VALUES (?, ?, ?, ?)")?;
    let mut field = conn.prepare("INSERT OR REPLACE INTO _fields VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?;
    let mut view = conn.prepare("INSERT OR REPLACE INTO _views VALUES (?, ?, ?, ?, ?, ?, ?)")?;
    for (pos, (t, name)) in base.tables.iter().zip(names).enumerate() {
        let na = next_autos.get(pos).copied().unwrap_or(t.next_auto);
        table.execute(params![t.id as i64, name, pos as i64, na as i64])?;
        for (i, (f, col)) in t.fields.iter().zip(column_names(t)).enumerate() {
            field.execute(params![f.id as i64, t.id as i64, name, col, i as i64, f.ty.key(), serde_json::to_string(&f.opts)?, f.desc])?;
        }
        for (i, v) in t.views.iter().enumerate() {
            let kind = serde_json::to_value(v.kind)?;
            view.execute(params![v.id as i64, t.id as i64, name, v.name, i as i64, kind.as_str().unwrap_or("grid"), view_config(&v.opts)])?;
        }
    }
    let mut meta = conn.prepare("INSERT INTO _meta VALUES (?, ?)")?;
    for (k, v) in [("format", FORMAT.to_string()), ("app", "Oh My Notes".to_string()), ("readme", README.to_string())] { meta.execute(params![k, v])?; }
    Ok(())
}

fn write_bodies_whole(conn: &Connection, base: &Base) -> Result<()> {
    conn.execute_batch("
        DROP TABLE IF EXISTS _record_bodies;
        CREATE TABLE _record_bodies (table_id INTEGER NOT NULL, rec_id INTEGER NOT NULL, body_xml TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (table_id, rec_id));")?;
    let mut rows: Vec<(i64, i64, &str, i64)> = vec![];
    for t in &base.tables {
        for r in &t.records {
            if let Some(body) = r.body_text() {
                rows.push((t.id as i64, r.id as i64, body, r.body_updated.unwrap_or(r.modified)));
            }
        }
    }
    rows.sort_by_key(|(tid, rid, ..)| (*tid, *rid));
    let mut stmt = conn.prepare("INSERT OR REPLACE INTO _record_bodies (table_id, rec_id, body_xml, updated_at) VALUES (?, ?, ?, ?)")?;
    for (tid, rid, body, updated) in rows {
        stmt.execute(params![tid, rid, body, updated])?;
    }
    Ok(())
}

fn write_bodies(conn: &Connection, base: &Base, file: &[String], dirty: Option<&Dirty>) -> Result<()> {
    let has_table = file.iter().any(|n| n == "_record_bodies");
    if let Some(d) = dirty
        && has_table
        && !d.meta
        && d.dropped.is_empty()
        && d.removed.values().all(HashSet::is_empty)
        && d.bodies.values().all(HashSet::is_empty)
    {
        return Ok(());
    }
    let any_bodies = base.tables.iter().any(|t| t.records.iter().any(Record::has_body));
    if !any_bodies {
        if has_table { conn.execute_batch("DROP TABLE IF EXISTS _record_bodies;")?; }
        return Ok(());
    }
    let Some(d) = dirty.filter(|d| !d.meta && has_table) else {
        return write_bodies_whole(conn, base);
    };
    let cols: Vec<String> = grid(conn, "PRAGMA table_info(_record_bodies)").iter().map(|r| text(&r[1])).collect();
    if cols.iter().map(String::as_str).ne(["table_id", "rec_id", "body_xml", "updated_at"]) {
        return write_bodies_whole(conn, base);
    }
    if !d.dropped.is_empty() {
        let alive: HashSet<i64> = base.tables.iter().map(|t| t.id as i64).collect();
        let existing: Vec<i64> = grid(conn, "SELECT DISTINCT table_id FROM _record_bodies").iter().filter_map(|r| int(&r[0])).collect();
        let mut del_t = conn.prepare("DELETE FROM _record_bodies WHERE table_id = ?")?;
        for tid in existing {
            if !alive.contains(&tid) { del_t.execute([tid])?; }
        }
    }
    let mut del = conn.prepare("DELETE FROM _record_bodies WHERE table_id = ? AND rec_id = ?")?;
    for (&tid, gone) in &d.removed {
        for &rid in gone { del.execute(params![tid as i64, rid as i64])?; }
    }
    let mut put_body = conn.prepare("INSERT OR REPLACE INTO _record_bodies (table_id, rec_id, body_xml, updated_at) VALUES (?, ?, ?, ?)")?;
    for (&tid, changed) in &d.bodies {
        if changed.is_empty() { continue; }
        let Some(t) = base.table(tid) else { continue };
        if changed.len() <= 8 {
            for &rid in changed {
                match t.record(rid).and_then(|r| r.body_text().map(|b| (b, r.body_updated.unwrap_or(r.modified)))) {
                    Some((body, updated)) => { put_body.execute(params![tid as i64, rid as i64, body, updated])?; }
                    None => { del.execute(params![tid as i64, rid as i64])?; }
                }
            }
        } else {
            let mut index = FxHashMap::with_capacity_and_hasher(t.records.len(), Default::default());
            for (i, r) in t.records.iter().enumerate() { index.insert(r.id, i); }
            for &rid in changed {
                match index.get(&rid).and_then(|&i| { let r = &t.records[i]; r.body_text().map(|b| (b, r.body_updated.unwrap_or(r.modified))) }) {
                    Some((body, updated)) => { put_body.execute(params![tid as i64, rid as i64, body, updated])?; }
                    None => { del.execute(params![tid as i64, rid as i64])?; }
                }
            }
        }
    }
    Ok(())
}

fn read_bodies(conn: &Connection, base: &mut Base, moved: &HashMap<u64, u64>, renamed: &HashMap<TableId, HashMap<RecId, RecId>>) {
    let cols: Vec<String> = grid(conn, "PRAGMA table_info(_record_bodies)").iter().map(|r| text(&r[1])).collect();
    let has_table_id = cols.iter().any(|c| c == "table_id");
    let has_rec_id = cols.iter().any(|c| c == "rec_id");
    let has_xml = cols.iter().any(|c| c == "body_xml");
    if !has_rec_id || !has_xml { return; }
    let has_updated = cols.iter().any(|c| c == "updated_at");
    if has_table_id {
        let sql = if has_updated {
            "SELECT table_id, rec_id, body_xml, updated_at FROM _record_bodies"
        } else {
            "SELECT table_id, rec_id, body_xml, 0 FROM _record_bodies"
        };
        let Ok(mut stmt) = conn.prepare(sql) else { return };
        let Ok(mut rows) = stmt.query([]) else { return };
        let mut table_idx: FxHashMap<TableId, usize> = FxHashMap::with_capacity_and_hasher(base.tables.len(), Default::default());
        for (i, t) in base.tables.iter().enumerate() { table_idx.insert(t.id, i); }
        let mut rec_indices: FxHashMap<usize, FxHashMap<RecId, usize>> = FxHashMap::default();
        while let Ok(Some(row)) = rows.next() {
            let Some(raw_tid) = row.get_ref(0).ok().and_then(int_ref).and_then(|i| u64::try_from(i).ok()) else { continue };
            let tid = moved.get(&raw_tid).copied().unwrap_or(raw_tid);
            let Some(&ti) = table_idx.get(&tid) else { continue };
            let Some(raw_rid) = row.get_ref(1).ok().and_then(int_ref).and_then(|i| u64::try_from(i).ok()) else { continue };
            let rid = renamed.get(&tid).and_then(|m| m.get(&raw_rid)).copied().unwrap_or(raw_rid);
            let body_cow: Cow<'_, str> = match row.get_ref(2) {
                Ok(ValueRef::Text(b)) => String::from_utf8_lossy(b),
                Ok(ValueRef::Blob(b)) => String::from_utf8_lossy(b),
                Ok(ValueRef::Integer(i)) => Cow::Owned(i.to_string()),
                Ok(ValueRef::Real(x)) => Cow::Owned(field::plain_number(x)),
                _ => continue,
            };
            let Some(body) = normalize_body(&body_cow) else { continue };
            let updated = row.get_ref(3).ok().and_then(int_ref).filter(|&u| u > 0);
            let t = &mut base.tables[ti];
            let ridx = rec_indices.entry(ti).or_insert_with(|| {
                let mut m = FxHashMap::with_capacity_and_hasher(t.records.len(), Default::default());
                for (i, r) in t.records.iter().enumerate() { m.insert(r.id, i); }
                m
            });
            if let Some(&ri) = ridx.get(&rid) {
                let r = &mut t.records[ri];
                r.body = Some(body);
                r.body_updated = updated.or(Some(r.modified));
            }
        }
    } else if let Some(t) = base.tables.first_mut() {
        let tid = t.id;
        let sql = if has_updated {
            "SELECT rec_id, body_xml, updated_at FROM _record_bodies"
        } else {
            "SELECT rec_id, body_xml, 0 FROM _record_bodies"
        };
        let Ok(mut stmt) = conn.prepare(sql) else { return };
        let Ok(mut rows) = stmt.query([]) else { return };
        let mut ridx = FxHashMap::with_capacity_and_hasher(t.records.len(), Default::default());
        for (i, r) in t.records.iter().enumerate() { ridx.insert(r.id, i); }
        while let Ok(Some(row)) = rows.next() {
            let Some(raw_rid) = row.get_ref(0).ok().and_then(int_ref).and_then(|i| u64::try_from(i).ok()) else { continue };
            let rid = renamed.get(&tid).and_then(|m| m.get(&raw_rid)).copied().unwrap_or(raw_rid);
            let body_cow: Cow<'_, str> = match row.get_ref(1) {
                Ok(ValueRef::Text(b)) => String::from_utf8_lossy(b),
                Ok(ValueRef::Blob(b)) => String::from_utf8_lossy(b),
                Ok(ValueRef::Integer(i)) => Cow::Owned(i.to_string()),
                Ok(ValueRef::Real(x)) => Cow::Owned(field::plain_number(x)),
                _ => continue,
            };
            let Some(body) = normalize_body(&body_cow) else { continue };
            let updated = row.get_ref(2).ok().and_then(int_ref).filter(|&u| u > 0);
            if let Some(&ri) = ridx.get(&rid) {
                let r = &mut t.records[ri];
                r.body = Some(body);
                r.body_updated = updated.or(Some(r.modified));
            }
        }
    }
}

fn write(conn: &Connection, base: &Base, dirty: Option<&Dirty>) -> Result<()> {
    let names = table_names(base);
    let file = tables(conn)?;
    let meta_ok = ["_tables", "_fields", "_views", "_meta"].iter().all(|m| file.iter().any(|n| n == m));
    if let Some(d) = dirty {
        for n in d.dropped.iter().filter(|n| user_table(n)) {
            let kept = base.tables.iter().zip(&names).any(|(t, name)| name.eq_ignore_ascii_case(n) && !d.schema.contains(&t.id));
            if !kept { conn.execute_batch(&format!("DROP TABLE IF EXISTS {}", q(n)))?; }
        }
    }
    for n in file.iter().filter(|n| user_table(n) && !super::sqlite_name_ok(n)) { conn.execute_batch(&format!("DROP TABLE IF EXISTS {}", q(n)))?; }
    let mut rewrote = false;
    let mut next_autos = Vec::with_capacity(base.tables.len());
    let mut patched_flags = Vec::with_capacity(base.tables.len());
    for (t, name) in base.tables.iter().zip(&names) {
        let can_patch = match dirty {
            Some(d) if !d.schema.contains(&t.id) && file.iter().any(|n| n.eq_ignore_ascii_case(name)) => {
                table_schema_matches(conn, t, name)
            }
            _ => false,
        };
        if can_patch {
            next_autos.push(patch(conn, t, name, dirty.unwrap())?);
            patched_flags.push(true);
        } else {
            write_table(conn, t, name)?;
            rewrote = true;
            next_autos.push(t.next_auto);
            patched_flags.push(false);
        }
    }
    write_bodies(conn, base, &file, dirty)?;
    let need_meta = match dirty {
        None => true,
        Some(d) => !meta_ok || rewrote || d.meta || !d.schema.is_empty() || !d.dropped.is_empty(),
    };
    if need_meta {
        if meta_ok
            && dirty.is_some()
            && let Ok(mut stmt) = conn.prepare("SELECT next_auto FROM _tables WHERE id = ?")
        {
            for ((t, na), &was_patched) in base.tables.iter().zip(&mut next_autos).zip(&patched_flags) {
                if was_patched && let Ok(existing) = stmt.query_row([t.id as i64], |r| r.get::<_, i64>(0)) {
                    *na = (*na).max(existing.max(0) as u64);
                }
            }
        }
        write_meta(conn, base, &names, &next_autos)?;
    } else if dirty.is_some() {
        let mut upd = conn.prepare("UPDATE _tables SET next_auto = MAX(next_auto, ?1) WHERE id = ?2 AND next_auto < ?1")?;
        for (t, &na) in base.tables.iter().zip(&next_autos) {
            upd.execute(params![na as i64, t.id as i64])?;
        }
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RowMeta {
    c: Option<i64>, m: Option<i64>, auto: Option<u64>, created: Option<String>, modified: Option<String>,
    #[serde(skip)] by: (Option<String>, Option<String>),
    #[serde(skip)] was: u64,
    #[serde(skip)] at: u64,
}

pub fn all_text(path: &Path) -> Result<String> {
    let conn = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let _ = conn.execute_batch("BEGIN");
    let mut out = String::new();
    for t in tables(&conn).with_context(|| format!("{} is not a SQLite database", path.display()))? {
        let mut stmt = conn.prepare(&format!("SELECT * FROM {}", q(&t)))?;
        let n = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            for i in 0..n { out.push_str(&text(&r.get::<_, Sql>(i)?)); out.push('\n'); }
        }
    }
    Ok(out)
}

pub fn rewrite_notes(path: &Path, f: impl Fn(&str) -> Option<String>) -> Result<usize> {
    let mut conn = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let file = tables(&conn)?;
    if !file.iter().any(|t| t == "_fields") { return Ok(0); }
    let columns: Vec<(String, String)> = grid(&conn, "SELECT table_name, name FROM _fields WHERE type = 'note'").iter().map(|r| (text(&r[0]), text(&r[1]))).filter(|(t, _)| file.contains(t)).collect();
    let mut changes = vec![];
    for (t, c) in &columns {
        let Ok(mut stmt) = conn.prepare(&format!("SELECT rowid, {c} FROM {t} WHERE {c} IS NOT NULL", t = q(t), c = q(c))) else { continue };
        let cells: Vec<(i64, String)> = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Sql>(1)?)))?.filter_map(|r| r.ok()).map(|(id, v)| (id, text(&v))).collect();
        for (id, href) in cells { if let Some(new) = f(&href) { changes.push((t.clone(), c.clone(), id, new)); } }
    }
    if changes.is_empty() { return Ok(0); }
    let (now, by) = (field::iso_utc(crate::time::now_ms() as i64), Writer::default().0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for (t, c, id, new) in &changes {
        let stamped = tx.execute(&format!("UPDATE {} SET {} = ?, \"_updated_at\" = ?, \"_updated_by\" = ? WHERE rowid = ?", q(t), q(c)), params![new, now, by, id]);
        if stamped.is_err() { tx.execute(&format!("UPDATE {} SET {} = ? WHERE rowid = ?", q(t), q(c)), params![new, id])?; }
    }
    tx.commit()?;
    wrote(path);
    Ok(changes.len())
}

pub fn replace_text(path: &Path, from: &str, to: &str) -> Result<usize> {
    let mut conn = open(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut n = 0;
    for t in tables(&tx)?.into_iter().filter(|t| user_table(t)) {
        let cols: Vec<String> = grid(&tx, &format!("PRAGMA table_info({})", q(&t))).iter().map(|r| text(&r[1])).collect();
        for c in cols {
            n += tx.execute(&format!("UPDATE {t} SET {c} = replace({c}, ?1, ?2) WHERE typeof({c}) = 'text' AND instr({c}, ?1) > 0", t = q(&t), c = q(&c)), params![from, to])?;
        }
    }
    tx.commit()?;
    if n > 0 { conn.execute_batch("VACUUM")?; wrote(path); }
    Ok(n)
}

pub fn load(path: &Path) -> Result<Base> { load_marked(path).map(|(base, _)| base) }

pub fn load_marked(path: &Path) -> Result<(Base, Dirty)> {
    let conn = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let _ = conn.execute_batch("BEGIN");
    let file = tables(&conn).with_context(|| format!("{} is not a SQLite database", path.display()))?;
    let has = |n: &str| file.iter().any(|x| x == n);
    let described = has("_tables") && has("_fields");
    let id = |v: &Sql| int(v).and_then(|i| u64::try_from(i).ok()).unwrap_or(0);
    let mut known: Vec<(Option<i64>, Table)> = if !described { vec![] } else {
        grid(&conn, "SELECT id, name, next_auto FROM _tables ORDER BY position, id").iter().map(|r| {
            (int(&r[0]), Table { id: id(&r[0]), name: text(&r[1]), next_auto: int(&r[2]).unwrap_or(0).max(0) as u64, ..Default::default() })
        }).collect()
    };
    for r in if described { grid(&conn, "SELECT table_id, id, name, type, options, description FROM _fields ORDER BY position, id") } else { vec![] } {
        let Some((_, t)) = known.iter_mut().find(|(tid, _)| tid.is_some() && *tid == int(&r[0])) else { continue };
        let opts: FieldOpts = serde_json::from_str(&text(&r[4])).unwrap_or_default();
        t.fields.push(Field { id: id(&r[1]), name: text(&r[2]), ty: FieldType::from_key(&text(&r[3])).unwrap_or(FieldType::Text), opts, desc: text(&r[5]) });
    }
    for r in if described { grid(&conn, "SELECT table_id, id, name, type, config FROM _views ORDER BY position, id") } else { vec![] } {
        let Some((_, t)) = known.iter_mut().find(|(tid, _)| tid.is_some() && *tid == int(&r[0])) else { continue };
        let kind = serde_json::from_value(serde_json::Value::String(text(&r[3]))).unwrap_or_default();
        let opts = serde_json::from_str(&text(&r[4])).unwrap_or_default();
        t.views.push(View { id: id(&r[1]), name: text(&r[2]), kind, opts });
    }
    let mut sid = stable_ids(&mut known);
    if !sid.table_moved.is_empty() || !sid.field_moved.is_empty() || !sid.global_field_moved.is_empty() {
        for (_, t) in &mut known {
            for f in &mut t.fields {
                if let Some(lt) = f.opts.link_table && let Some(&n) = sid.table_moved.get(&lt) {
                    f.opts.link_table = Some(n);
                }
            }
        }
        for (_, t) in &mut known {
            let tid = t.id;
            let via_tables: HashMap<FieldId, TableId> = t.fields.iter().filter_map(|f| Some((f.id, f.opts.link_table?))).collect();
            let own_map = sid.field_moved.get(&tid);
            let map_in = |table_id: Option<TableId>, old: FieldId| -> Option<FieldId> {
                table_id.and_then(|ot| sid.field_moved.get(&ot).and_then(|m| m.get(&old).copied()))
                    .or_else(|| sid.global_field_moved.get(&old).copied())
            };
            for f in &mut t.fields {
                if let Some(v) = f.opts.via && let Some(n) = map_in(Some(tid), v) { f.opts.via = Some(n); }
                if let Some(b) = f.opts.back && let Some(n) = map_in(f.opts.link_table, b) { f.opts.back = Some(n); }
                if let Some(tg) = f.opts.target {
                    let target_table = f.opts.via.and_then(|v| via_tables.get(&v).copied());
                    if let Some(n) = map_in(target_table, tg) { f.opts.target = Some(n); }
                }
            }
            if let Some(m) = own_map {
                for v in &mut t.views { super::ops::rename_fields(&mut v.opts, m); }
            }
        }
    }
    let mut rest: Vec<&String> = file.iter().filter(|n| user_table(n)).collect();
    let mut found: Vec<(&String, Table, bool)> = vec![];
    for (_, t) in known {
        let Some(k) = rest.iter().position(|n| **n == t.name).or_else(|| rest.iter().position(|n| n.eq_ignore_ascii_case(&t.name))) else { continue };
        found.push((rest.remove(k), t, true));
    }
    for (k, n) in rest.into_iter().enumerate() {
        let id = stable_id(IdKind::Table, 0, 0, (found.len() + k) as u64, |x| sid.kept.contains(&x));
        sid.kept.insert(id);
        found.push((n, Table { id, next_auto: 1, ..Default::default() }, false));
    }
    let mut ids = IdGen::default();
    ids.take(sid.kept);
    let mut base = Base::default();
    let mut dirty = Dirty { meta: sid.replaced, ..Default::default() };
    let mut renamed: HashMap<TableId, HashMap<RecId, RecId>> = HashMap::new();
    let mut ours = HashSet::new();
    for i in 0..found.len() {
        let name = safe_name(found[i].0, "数据表", |x| base.tables.iter().any(|t| t.name.eq_ignore_ascii_case(x)) || found[i + 1..].iter().any(|f| f.0.eq_ignore_ascii_case(x)));
        let (sql, t, described) = &mut found[i];
        t.name = name;
        if *described { ours.insert(t.id); }
        if let Some(t) = read_table(&conn, sql, std::mem::take(t), *described, &mut ids, &mut dirty, &mut renamed) { base.tables.push(t); }
    }
    for t in &mut base.tables {
        let links: Vec<(FieldId, &HashMap<RecId, RecId>)> = t.fields.iter().filter(|f| f.ty == FieldType::Link).filter_map(|f| Some((f.id, renamed.get(&f.opts.link_table?)?))).collect();
        for r in &mut t.records {
            for (f, to) in &links {
                let Some(Value::Links(l)) = r.cells.get_mut(f) else { continue };
                if !l.iter().any(|id| to.contains_key(id)) { continue; }
                for id in l.iter_mut() { if let Some(n) = to.get(id) { *id = *n; } }
                if ours.contains(&t.id) { dirty.row(t.id, r.id); }
            }
        }
    }
    if has("_record_bodies") { read_bodies(&conn, &mut base, &sid.table_moved, &renamed); }
    base.ids = ids;
    Ok((base, dirty))
}

struct StableIds {
    kept: HashSet<u64>,
    table_moved: HashMap<u64, u64>,
    field_moved: HashMap<TableId, HashMap<FieldId, FieldId>>,
    global_field_moved: HashMap<FieldId, FieldId>,
    replaced: bool,
}

fn keep_or_alloc(slot: &mut u64, kind: IdKind, table: u64, seq: u64, good: &mut HashSet<u64>, kept: &mut HashSet<u64>, replaced: &mut bool) -> Option<u64> {
    let old = *slot;
    if (1..ID_LIMIT).contains(&old) && kept.insert(old) {
        return None;
    }
    let new = stable_id(kind, old, table, seq, |x| good.contains(&x) || kept.contains(&x));
    kept.insert(new);
    good.insert(new);
    *slot = new;
    *replaced = true;
    Some(old)
}

fn stable_ids(known: &mut [(Option<i64>, Table)]) -> StableIds {
    let mut good: HashSet<u64> = known.iter().flat_map(|(_, t)| t.all_ids()).filter(|i| (1..ID_LIMIT).contains(i)).collect();
    let mut kept = HashSet::new();
    let mut kept_tables = HashSet::new();
    let mut kept_fields = HashSet::new();
    let mut table_moved = HashMap::new();
    let mut field_moved: HashMap<TableId, HashMap<FieldId, FieldId>> = HashMap::new();
    let mut global_field_moved = HashMap::new();
    let mut replaced = false;
    for (i, (_, t)) in known.iter_mut().enumerate() {
        match keep_or_alloc(&mut t.id, IdKind::Table, 0, i as u64, &mut good, &mut kept, &mut replaced) {
            None => { kept_tables.insert(t.id); }
            Some(old) => {
                if !kept_tables.contains(&old) {
                    table_moved.entry(old).or_insert(t.id);
                }
            }
        }
    }
    for (_, t) in known.iter_mut() {
        let tid = t.id;
        let mut table_kept_fields = HashSet::new();
        for (j, f) in t.fields.iter_mut().enumerate() {
            match keep_or_alloc(&mut f.id, IdKind::Field, tid, j as u64, &mut good, &mut kept, &mut replaced) {
                None => {
                    kept_fields.insert(f.id);
                    table_kept_fields.insert(f.id);
                }
                Some(old) => {
                    if !table_kept_fields.contains(&old) {
                        field_moved.entry(tid).or_default().entry(old).or_insert(f.id);
                    }
                    if !kept_fields.contains(&old) {
                        global_field_moved.entry(old).or_insert(f.id);
                    }
                }
            }
            for (k, o) in f.opts.options.iter_mut().enumerate() {
                keep_or_alloc(&mut o.id, IdKind::Option, tid, (j as u64) << 20 | k as u64, &mut good, &mut kept, &mut replaced);
            }
        }
    }
    for (_, t) in known.iter_mut() {
        let tid = t.id;
        for (j, v) in t.views.iter_mut().enumerate() {
            keep_or_alloc(&mut v.id, IdKind::View, tid, j as u64, &mut good, &mut kept, &mut replaced);
        }
    }
    StableIds { kept, table_moved, field_moved, global_field_moved, replaced }
}

enum Place { Key(String), Row(f64) }

fn guess(conn: &Connection, table: &str, col: &str, decl: &str) -> FieldType {
    let cells: Vec<String> = grid(conn, &format!("SELECT {c} FROM {table} WHERE {c} IS NOT NULL", c = q(col))).iter().map(|r| text(&r[0])).collect();
    if decl.contains("BOOL") && cells.iter().all(|s| s == "0" || s == "1") { return FieldType::Checkbox; }
    if ["INT", "REAL", "FLOA", "DOUB", "NUM", "DEC"].iter().any(|k| decl.contains(k)) && cells.iter().all(|s| field::parse_number(s).is_some()) { return FieldType::Number; }
    field::infer_type(cells.iter().map(String::as_str))
}

fn read_table(conn: &Connection, sql: &str, mut t: Table, described: bool, ids: &mut IdGen, dirty: &mut Dirty, renamed: &mut HashMap<TableId, HashMap<RecId, RecId>>) -> Option<Table> {
    let n = q(sql);
    let mut stmt = conn.prepare(&format!("SELECT rowid, * FROM {n}")).or_else(|_| conn.prepare(&format!("SELECT NULL, * FROM {n}"))).ok()?;
    let cols: Vec<String> = stmt.column_names().skip(1).map(str::to_string).collect();
    let info = grid(conn, &format!("PRAGMA table_xinfo({n})"));
    let keys = info.iter().filter(|r| int(&r[5]).is_some_and(|k| k > 0)).count();
    let is_id = |c: &str| c.eq_ignore_ascii_case("id") && keys == 1 && info.iter().any(|r| text(&r[1]) == c && int(&r[5]) == Some(1) && text(&r[2]).eq_ignore_ascii_case("INTEGER"));
    let col = |name: &str| cols.iter().position(|c| c == name);
    let (order_at, meta_at) = (col("_order"), col("_meta"));
    let [made_at, changed_at, made_by, changed_by, auto_at] = ["_created_at", "_updated_at", "_created_by", "_updated_by", "_auto"].map(col);
    let system = [order_at, meta_at, made_at, changed_at, made_by, changed_by, auto_at];
    let mut free: Vec<usize> = (0..cols.len()).filter(|i| !is_id(&cols[*i]) && !system.contains(&Some(*i))).collect();
    let mut at: Vec<Option<usize>> = vec![];
    for mut f in std::mem::take(&mut t.fields) {
        let Some(k) = free.iter().position(|i| cols[*i] == f.name).or_else(|| free.iter().position(|i| cols[*i].eq_ignore_ascii_case(&f.name))) else { continue };
        f.name = cols[free[k]].clone();
        at.push(Some(free.remove(k)));
        t.fields.push(f);
    }
    let guessed = t.fields.is_empty();
    for (k, &i) in free.iter().enumerate() {
        let name = safe_name(&cols[i], "字段", |x| t.fields.iter().any(|f| f.name.eq_ignore_ascii_case(x)) || free[k + 1..].iter().any(|j| cols[*j].eq_ignore_ascii_case(x)));
        let decl = info.iter().find(|r| text(&r[1]) == cols[i]).map(|r| text(&r[2]).to_ascii_uppercase()).unwrap_or_default();
        let ty = guess(conn, &n, &cols[i], &decl);
        t.fields.push(Field { id: ids.stable(IdKind::Field, 0, t.id, i as u64), name, ty, opts: field::default_opts(ty), desc: String::new() });
        at.push(Some(i));
    }
    if guessed && let Some(f) = t.fields.first_mut().filter(|f| matches!(f.ty, FieldType::SingleSelect | FieldType::Checkbox)) { f.ty = FieldType::Text; }
    if t.fields.is_empty() {
        t.fields.push(Field { id: ids.stable(IdKind::Field, 0, t.id, cols.len() as u64), name: "文本".into(), ty: FieldType::Text, opts: FieldOpts::default(), desc: String::new() });
        at.push(None);
    }

    let opts_before: Vec<usize> = t.fields.iter().map(|f| f.opts.options.len()).collect();
    let mut recs: Vec<(Option<Place>, bool, Record, RowMeta)> = vec![];
    let zone = zone();
    let mut rows = stmt.query([]).ok()?;
    while let Ok(Some(row)) = rows.next() {
        let (id, was) = match row.get_ref(0) { Ok(ValueRef::Integer(i)) if i > 0 => if (i as u64) < ID_LIMIT { (Some(i as u64), 0) } else { (None, i as u64) }, _ => (None, 0) };
        let order = order_at.and_then(|c| match row.get_ref(c + 1) {
            Ok(ValueRef::Text(b)) => Some(Place::Key(String::from_utf8_lossy(b).into_owned())),
            Ok(ValueRef::Integer(i)) => Some(Place::Row(i as f64)),
            Ok(ValueRef::Real(x)) => Some(Place::Row(x)),
            _ => None,
        });
        let mut meta: RowMeta = meta_at.and_then(|c| match row.get_ref(c + 1) { Ok(ValueRef::Text(b)) => serde_json::from_slice(b).ok(), _ => None }).unwrap_or_default();
        let get = |at: Option<usize>| at.and_then(|c| row.get_ref(c + 1).ok());
        let words = |at| match get(at) { Some(ValueRef::Text(b)) => Some(String::from_utf8_lossy(b).trim().to_string()).filter(|s| !s.is_empty()), _ => None };
        let time = |at| match get(at) {
            Some(ValueRef::Text(b)) => std::str::from_utf8(b).ok().map(str::trim).filter(|s| !s.is_empty()).and_then(field::parse_iso).map(|ms| ms + zone),
            _ => None,
        };
        if let Some(c) = time(made_at) { meta.c = Some(c); }
        if let Some(m) = time(changed_at) { meta.m = Some(m); }
        meta.by = (words(made_by), words(changed_by));
        match get(auto_at) {
            Some(ValueRef::Integer(i)) if i >= 0 => meta.auto = Some(i as u64),
            Some(ValueRef::Real(x)) if x >= 0. && x.fract() == 0. => meta.auto = Some(x as u64),
            Some(ValueRef::Text(b)) => if let Ok(i) = std::str::from_utf8(b).unwrap_or("").trim().parse::<u64>() { meta.auto = Some(i) },
            _ => {}
        }
        let mut r = Record { id: id.unwrap_or(0), ..Default::default() };
        for (f, c) in t.fields.iter_mut().zip(&at) {
            let Some(Ok(v)) = c.map(|c| row.get_ref(c + 1)) else { continue };
            match (f.ty, read(f, v, ids)) {
                (_, Value::Empty) => {}
                (FieldType::AutoNumber, Value::Number(n)) => { meta.auto.get_or_insert(n as u64); }
                (FieldType::CreatedTime, Value::Date(d)) => { meta.c.get_or_insert(d); }
                (FieldType::ModifiedTime, Value::Date(d)) => { meta.m.get_or_insert(d); }
                (FieldType::AutoNumber | FieldType::CreatedTime | FieldType::ModifiedTime, _) => {}
                (_, v) => { r.cells.insert(f.id, v); }
            }
        }
        (meta.was, meta.at) = (was, recs.len() as u64);
        recs.push((order, id.is_some(), r, meta));
    }
    drop(rows);
    if described && t.fields.iter().zip(&opts_before).any(|(f, &n)| f.opts.options.len() > n) {
        dirty.meta = true;
    }
    let id = |r: &(Option<Place>, bool, Record, RowMeta)| if r.1 { r.2.id } else { RecId::MAX };
    if recs.iter().any(|r| matches!(r.0, Some(Place::Row(_)))) {
        let row = |p: &Option<Place>| match p { Some(Place::Row(x)) => *x, _ => f64::INFINITY };
        recs.sort_by(|a, b| row(&a.0).total_cmp(&row(&b.0)).then(id(a).cmp(&id(b))));
    } else {
        for r in &mut recs { if let Some(Place::Key(k)) = r.0.take() { r.2.ord = k; } }
        recs.sort_by(|a, b| (a.2.ord.is_empty(), &a.2.ord, id(a)).cmp(&(b.2.ord.is_empty(), &b.2.ord, id(b))));
    }
    let mut have: HashSet<RecId> = recs.iter().filter(|r| r.1).map(|r| r.2.id).collect();
    let mut marked = vec![];
    for r in recs.iter_mut().filter(|r| !r.1) {
        r.2.id = stable_id(IdKind::Record, r.3.was, t.id, r.3.at, |id| have.contains(&id));
        have.insert(r.2.id);
        marked.push(r.2.id);
        if r.3.was != 0 {
            renamed.entry(t.id).or_default().insert(r.3.was, r.2.id);
            if described { dirty.removed.entry(t.id).or_default().insert(r.3.was); }
        } else if described {
            dirty.schema.insert(t.id);
        }
    }
    t.next_auto = t.next_auto.max(recs.iter().filter_map(|r| r.3.auto).max().map_or(0, |a| a + 1)).max(if described { 0 } else { 1 });
    let now = field::now();
    if described && meta_at.is_some() { dirty.schema.insert(t.id); }
    for (_, _, mut r, meta) in recs {
        let c = meta.c.or_else(|| meta.created.as_deref().and_then(field::parse_date));
        let m = meta.m.or_else(|| meta.modified.as_deref().and_then(field::parse_date));
        r.created = c.or(m).unwrap_or(now);
        r.modified = m.unwrap_or(r.created);
        r.auto = meta.auto.unwrap_or_else(|| { t.next_auto += 1; t.next_auto - 1 });
        (r.created_by, r.updated_by) = meta.by;
        t.records.push(r);
    }
    marked.extend(super::order::repair(&mut t.records));
    if described { for id in marked { dirty.row(t.id, id); } }
    if t.views.is_empty() {
        t.views.push(View { id: ids.stable(IdKind::View, 0, t.id, 0), name: "表格视图".into(), kind: ViewKind::Grid, opts: ViewOpts::default() });
    }
    Some(t)
}

fn opt_id(f: &mut Field, name: &str, ids: &mut IdGen) -> OptId {
    match f.option_named(name) {
        Some(o) => o.id,
        None => {
            let (id, color) = (ids.stable(IdKind::Option, 0, f.id, f.opts.options.len() as u64), (f.opts.options.len() % 10) as u8);
            f.opts.options.push(SelectOption { id, name: name.to_string(), color });
            id
        }
    }
}

fn read(f: &mut Field, v: ValueRef, ids: &mut IdGen) -> Value {
    use FieldType::*;
    let string = |v: ValueRef| match v {
        ValueRef::Text(b) | ValueRef::Blob(b) => String::from_utf8_lossy(b).into_owned(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(x) => field::plain_number(x),
        ValueRef::Null => String::new(),
    };
    match (f.ty, v) {
        (_, ValueRef::Null) | (Formula | Lookup, _) => Value::Empty,
        (t, ValueRef::Text(b)) if t.textual() => if b.is_empty() { Value::Empty } else { Value::Text(String::from_utf8_lossy(b).into_owned()) },
        (t, v) if t.textual() => Value::Text(string(v)).normal(),
        (_, ValueRef::Blob(_)) => Value::Empty,
        (Note, ValueRef::Text(b)) => {
            let s = String::from_utf8_lossy(b);
            let trimmed = s.trim();
            if trimmed.is_empty() { Value::Empty } else { Value::Text(trimmed.to_string()) }
        }
        (Note, v) => Value::Text(string(v).trim().to_string()).normal(),
        (Checkbox, ValueRef::Integer(i)) => Value::Bool(i != 0).normal(),
        (Checkbox, ValueRef::Real(x)) => Value::Bool(x != 0.).normal(),
        (Checkbox, ValueRef::Text(b)) => match std::str::from_utf8(b) { Ok(s) => field::parse(f, s), Err(_) => field::parse(f, &String::from_utf8_lossy(b)) },
        (t, ValueRef::Integer(i)) if t.numeric() => Value::Number(i as f64),
        (t, ValueRef::Real(x)) if t.numeric() => Value::Number(x),
        (t, ValueRef::Text(b)) if t.numeric() => match std::str::from_utf8(b) { Ok(s) => field::parse_number(s), Err(_) => field::parse_number(&String::from_utf8_lossy(b)) }.map(Value::Number).unwrap_or(Value::Empty),
        (t, ValueRef::Integer(i)) if t.is_date() => Value::Date(i),
        (t, ValueRef::Real(x)) if t.is_date() => Value::Date(x as i64),
        (t, ValueRef::Text(b)) if t.is_date() => match std::str::from_utf8(b) { Ok(s) => text_date(s), Err(_) => text_date(&String::from_utf8_lossy(b)) }.map(Value::Date).unwrap_or(Value::Empty),
        (SingleSelect | MultiSelect | Person, ValueRef::Text(b)) => {
            if b.is_empty() { return Value::Empty; }
            if f.ty == SingleSelect && b[0] != b'[' {
                let s = String::from_utf8_lossy(b);
                return Value::Select(vec![opt_id(f, &s, ids)]).normal();
            }
            if b[0] == b'[' && let Ok(names) = serde_json::from_slice::<Vec<Cow<'_, str>>>(b) {
                let out = names.iter().filter(|n| !n.is_empty()).map(|n| opt_id(f, n, ids)).collect();
                return Value::Select(out).normal();
            }
            let s = String::from_utf8_lossy(b);
            let names = if f.ty == SingleSelect && !(b[0] == b'[' && serde_json::from_slice::<Vec<serde_json::Value>>(b).is_ok()) {
                vec![s.into_owned()]
            } else {
                field::split_list(&s)
            };
            let out = names.iter().filter(|n| !n.is_empty()).map(|n| opt_id(f, n, ids)).collect();
            Value::Select(out).normal()
        }
        (SingleSelect | MultiSelect | Person, v) => {
            let s = string(v);
            let names = if f.ty == SingleSelect && !(s.starts_with('[') && serde_json::from_str::<Vec<serde_json::Value>>(&s).is_ok()) { vec![s] } else { field::split_list(&s) };
            let out = names.iter().filter(|n| !n.is_empty()).map(|n| opt_id(f, n, ids)).collect();
            Value::Select(out).normal()
        }
        (Link, ValueRef::Integer(i)) => u64::try_from(i).map(|i| Value::Links(vec![i])).unwrap_or(Value::Empty),
        (Link, ValueRef::Text(b)) => serde_json::from_slice::<Vec<RecId>>(b).map(|ids| Value::Links(ids).normal()).unwrap_or_else(|_| field::parse(f, &String::from_utf8_lossy(b))),
        (Link, v) => { let s = string(v); serde_json::from_str::<Vec<RecId>>(&s).map(|ids| Value::Links(ids).normal()).unwrap_or_else(|_| field::parse(f, &s)) }
        (Attachment, ValueRef::Text(b)) => serde_json::from_slice::<Vec<super::model::Attachment>>(b).map(|fs| Value::Files(fs).normal()).unwrap_or_else(|_| field::parse(f, &String::from_utf8_lossy(b))),
        (Attachment, v) => { let s = string(v); serde_json::from_str::<Vec<super::model::Attachment>>(&s).map(|fs| Value::Files(fs).normal()).unwrap_or_else(|_| field::parse(f, &s)) }
        _ => Value::Empty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::ops::{BaseOp, Doc, Op};
    use crate::table::order;
    use std::path::PathBuf;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("oh-my-notes-table-{}-{}-{tag}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
        fn file(&self, name: &str) -> PathBuf { self.0.join(name) }
    }
    impl Drop for Tmp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn reload(path: &Path) -> Base { Doc::new(load(path).unwrap()).base }

    fn dump(path: &Path) -> String {
        let conn = Connection::open(path).unwrap();
        let mut out = String::new();
        for t in grid(&conn, "SELECT name, sql FROM sqlite_master WHERE type='table' ORDER BY name") {
            out.push_str(&format!("== {}\n{}\n", text(&t[0]), text(&t[1])));
            for row in grid(&conn, &format!("SELECT * FROM {} ORDER BY rowid", q(&text(&t[0])))) { out.push_str(&format!("{row:?}\n")); }
        }
        out
    }

    fn fld(b: &mut Base, name: &str, ty: FieldType) -> Field { Field { id: b.new_id(), name: name.into(), ty, opts: field::default_opts(ty), desc: String::new() } }

    fn choices(b: &mut Base, mut f: Field, names: &[&str]) -> Field {
        for (i, n) in names.iter().enumerate() { f.opts.options.push(SelectOption { id: b.new_id(), name: n.to_string(), color: (i * 3 % 10) as u8 }); }
        f
    }

    const T0: i64 = 1_800_000_123_456;

    fn library() -> Base {
        use FieldType::*;
        let mut b = Base::default();
        let (books, authors) = (b.new_id(), b.new_id());
        let name = fld(&mut b, "姓名", Text);
        let mut works = fld(&mut b, "作品", Link);
        let mut title = fld(&mut b, "书名", Text);
        title.opts.unique = true;
        let state = { let f = fld(&mut b, "状态", SingleSelect); choices(&mut b, f, &["想读", "在读", "读完", "[暂存]"]) };
        let tags = { let f = fld(&mut b, "标签", MultiSelect); choices(&mut b, f, &["小说", "科幻", "历史, 传记"]) };
        let reader = { let f = fld(&mut b, "读者", Person); choices(&mut b, f, &["小明", "小红"]) };
        let mut start = fld(&mut b, "开始", Date);
        start.opts.time = true;
        start.opts.date = DateFmt::Cn;
        let cover = fld(&mut b, "封面", Attachment);
        let mut pages = fld(&mut b, "页数", Number);
        pages.opts.precision = Some(0);
        pages.opts.style = NumberStyle::Thousands;
        pages.desc = "不含附录".into();
        let done = fld(&mut b, "读完", Checkbox);
        let url = fld(&mut b, "链接", Url);
        let mut twice = fld(&mut b, "两倍页数", Formula);
        twice.opts.formula = "{页数}*2".into();
        let mut who = fld(&mut b, "作者信息", Lookup);
        let mut no = fld(&mut b, "编号", AutoNumber);
        no.opts.prefix = "B-".into();
        let phone = fld(&mut b, "电话", Phone);
        let email = fld(&mut b, "邮箱", Email);
        let place = fld(&mut b, "地点", Location);
        let barcode = fld(&mut b, "条码", Barcode);
        let progress = fld(&mut b, "进度", Progress);
        let price = fld(&mut b, "价格", Currency);
        let rating = fld(&mut b, "评分", Rating);
        let mut author = fld(&mut b, "作者", Link);
        let created = fld(&mut b, "创建", CreatedTime);
        let modified = fld(&mut b, "更新", ModifiedTime);
        let broken = fld(&mut b, "失效引用", Lookup);
        author.opts.link_table = Some(authors);
        author.opts.back = Some(works.id);
        works.opts.link_table = Some(books);
        works.opts.back = Some(author.id);
        who.opts.via = Some(author.id);
        who.opts.target = Some(name.id);
        let lookup = |b: &mut Base, n: &str, target: FieldId, rollup: Rollup| { let mut f = fld(b, n, Lookup); f.opts.via = Some(works.id); f.opts.target = Some(target); f.opts.rollup = rollup; f };
        let count = lookup(&mut b, "作品数", title.id, Rollup::Count);
        let titles = lookup(&mut b, "作品名", title.id, Rollup::Values);
        let total = lookup(&mut b, "页数合计", pages.id, Rollup::Sum);
        let first = lookup(&mut b, "最早开始", start.id, Rollup::Min);

        let rec = |id: RecId, cells: Vec<(FieldId, Value)>| Record { id, cells: cells.into_iter().collect(), created: T0 + id as i64 * 1000, modified: T0 + id as i64 * 77_777, auto: id + 10, ord: String::new(),
            created_by: (!id.is_multiple_of(3)).then(|| "user".into()), updated_by: (!id.is_multiple_of(3)).then(|| format!("agent:读书 {id}")), ..Default::default() };
        let pick = |f: &Field, names: &[&str]| Value::Select(names.iter().map(|n| f.option_named(n).unwrap().id).collect());
        let file = |n: &str| super::super::model::Attachment { path: format!(".assets/{n}"), name: n.to_string() };
        let text = |s: &str| Value::Text(s.to_string());
        let book_rows = vec![
            rec(1, vec![(title.id, text("三体")), (state.id, pick(&state, &["读完"])), (tags.id, pick(&tags, &["小说", "科幻"])), (reader.id, pick(&reader, &["小红", "小明"])),
                (start.id, Value::Date(field::date_ms(2026, 11, 17, 9, 30))), (cover.id, Value::Files(vec![file("a.png"), file("带 空格.jpg")])), (pages.id, Value::Number(302.)),
                (done.id, Value::Bool(true)), (url.id, text("https://example.com/三体")), (phone.id, text("010-1234")), (email.id, text("a@b.c")), (place.id, text("北京")),
                (barcode.id, text("9787536692930")), (progress.id, Value::Number(0.5)), (price.id, Value::Number(23.5)), (rating.id, Value::Number(4.)), (author.id, Value::Links(vec![1]))]),
            rec(2, vec![(title.id, text("球状闪电")), (state.id, pick(&state, &["[暂存]"])), (tags.id, pick(&tags, &["历史, 传记"])), (start.id, Value::Date(field::date_ms(1969, 12, 31, 0, 0))),
                (pages.id, Value::Number(-1.5e300)), (price.id, Value::Number(1e20)), (progress.id, Value::Number(1. / 3.)), (author.id, Value::Links(vec![1, 2]))]),
            rec(3, vec![(title.id, text("带\"引号\"\n和换行 'x' [1]")), (start.id, Value::Date(field::date_ms(2026, 1, 2, 3, 4) + 5_678)), (pages.id, Value::Number(0.)), (barcode.id, text("0012")),
                (state.id, pick(&state, &["想读"])), (reader.id, pick(&reader, &["小明"]))]),
            rec(7, vec![]),
        ];
        let author_rows = vec![
            rec(1, vec![(name.id, text("刘慈欣")), (works.id, Value::Links(vec![1, 2]))]),
            rec(2, vec![(name.id, text("佚名")), (works.id, Value::Links(vec![2]))]),
            rec(3, vec![]),
        ];
        let grid = |b: &mut Base, name: &str, kind: ViewKind, opts: ViewOpts| View { id: b.new_id(), name: name.into(), kind, opts };
        let cond = |f: &Field, op: FilterOp, value: &str, date: DateRef| Cond { field: f.id, op, value: value.into(), date };
        let busy = ViewOpts {
            order: vec![pages.id, state.id, title.id],
            hidden: [cover.id, url.id, phone.id, email.id, place.id].into_iter().collect(),
            widths: [(title.id, 300.5), (pages.id, 88.1), (state.id, 120.)].into_iter().collect(),
            frozen: 2,
            row_height: RowHeight::Tall,
            filter: Filter { all: false, conds: vec![cond(&state, FilterOp::Is, "在读", DateRef::Exact), cond(&start, FilterOp::After, "", DateRef::ThisMonth), cond(&pages, FilterOp::Gt, "100", DateRef::Exact)] },
            sorts: vec![SortBy { field: pages.id, desc: true }, SortBy { field: title.id, desc: false }],
            groups: vec![SortBy { field: state.id, desc: false }],
            stats: [(pages.id, Stat::Sum), (title.id, Stat::Count)].into_iter().collect(),
            colors: vec![ColorRule { filter: Filter { all: true, conds: vec![cond(&done, FilterOp::Is, "true", DateRef::Exact)] }, color: 3 }],
            folded: ["读完".to_string(), "想读\u{1f}x".to_string(), String::new()].into_iter().collect(),
            ..Default::default()
        };
        let views = vec![
            grid(&mut b, "全部", ViewKind::Grid, ViewOpts { frozen: 1, ..Default::default() }),
            grid(&mut b, "在读", ViewKind::Grid, busy),
            grid(&mut b, "看板", ViewKind::Kanban, ViewOpts { stack: Some(state.id), cover: Some(cover.id), ..Default::default() }),
            grid(&mut b, "日历", ViewKind::Calendar, ViewOpts { date: Some(start.id), ..Default::default() }),
            grid(&mut b, "甘特", ViewKind::Gantt, ViewOpts { date: Some(start.id), end: Some(start.id), ..Default::default() }),
            grid(&mut b, "表单", ViewKind::Form, ViewOpts::default()),
        ];
        let author_views = vec![grid(&mut b, "表格", ViewKind::Grid, ViewOpts { frozen: 1, ..Default::default() })];
        b.tables.push(Table {
            id: books, name: "读书清单".into(),
            fields: vec![title, state, tags, reader, start, cover, pages, done, url, twice, who, no, phone, email, place, barcode, progress, price, rating, author, created, modified, broken],
            records: book_rows, views, next_auto: 30,
        });
        b.tables.push(Table { id: authors, name: "作者".into(), fields: vec![name, works, count, titles, total, first], records: author_rows, views: author_views, next_auto: 14 });
        for t in &mut b.tables { crate::table::order::repair(&mut t.records); }
        Doc::new(b).base
    }

    #[test]
    fn every_type_round_trips() {
        let dir = Tmp::new("types");
        let path = dir.file("deep/er/读书清单.sqlite");
        let base = library();
        let a = &base.tables[1];
        assert_eq!(a.records[0].get(a.fields[3].id), &Value::List(vec![Value::Text("三体".into()), Value::Text("球状闪电".into())]));
        assert_eq!(a.records[0].get(a.fields[2].id), &Value::Number(2.));
        assert_eq!(a.records[0].get(a.fields[5].id), &Value::Date(field::date_ms(1969, 12, 31, 0, 0)));
        assert_eq!(base.tables[0].records[0].get(base.tables[0].fields[22].id), &Value::Error(crate::table::calc::BAD_REF.into()));
        create(&path, &base).unwrap();
        assert_eq!(reload(&path), base);
        let raw = load(&path).unwrap();
        assert!(raw.all_ids().eq(base.all_ids()));
        assert!(raw.tables[0].records[0].get(base.tables[0].fields[11].id).is_empty());
        assert!(create(&path, &base).is_err());
        assert!(load(&dir.file("missing.sqlite")).is_err());
        std::fs::write(dir.file("not.sqlite"), "this is not a database, just some text that is long enough to have a header").unwrap();
        assert!(load(&dir.file("not.sqlite")).is_err());
        let empty = dir.file("empty.sqlite");
        create(&empty, &Base::default()).unwrap();
        assert_eq!(load(&empty).unwrap(), Base::default());
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn the_file_reads_as_the_app_shows() {
        let dir = Tmp::new("readable");
        let path = dir.file("a.sqlite");
        let base = library();
        let base_ids: Vec<i64> = base.tables.iter().map(|t| t.id as i64).collect();
        create(&path, &base).unwrap();
        let conn = Connection::open(&path).unwrap();
        assert_eq!(tables(&conn).unwrap(), ["读书清单", "作者", "_tables", "_fields", "_views", "_meta"]);
        let rows = grid(&conn, r#"select "书名", "状态", "标签", "读者", "开始", "读完", "页数", "进度", "评分", "作者", "封面", "编号", "创建", id, _order from "读书清单" order by _order"#);
        let t = |s: &str| Sql::Text(s.into());
        assert_eq!(rows[0], [t("三体"), t("读完"), t(r#"["小说","科幻"]"#), t(r#"["小红","小明"]"#), t("2026-11-17 09:30"), Sql::Integer(1), Sql::Integer(302), Sql::Real(0.5), Sql::Integer(4), t("[1]"),
            t(r#"[{"path":".assets/a.png","name":"a.png"},{"path":".assets/带 空格.jpg","name":"带 空格.jpg"}]"#), Sql::Integer(11), t("2027-01-15 08:02:04.456"), Sql::Integer(1), t("a0")]);
        assert_eq!(rows[1][..5], [t("球状闪电"), t(r#"["[暂存]"]"#), t(r#"["历史, 传记"]"#), Sql::Null, t("1969-12-31")]);
        assert_eq!((&rows[2][4], &rows[2][5], &rows[2][6]), (&t("2026-01-02 03:04:05.678"), &Sql::Integer(0), &Sql::Integer(0)));
        assert_eq!(rows[3][..11], [Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Integer(0), Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Null]);
        assert_eq!(rows[3][13..], [Sql::Integer(7), t("a3")]);
        let rows = grid(&conn, r#"select "姓名", "作品", "作品数", "作品名", "页数合计", "最早开始" from "作者" order by _order"#);
        assert_eq!(rows[0], [t("刘慈欣"), t("[1,2]"), Sql::Integer(2), t(r#"["三体","球状闪电"]"#), Sql::Real(-1.5e300), t("1969-12-31")]);
        assert_eq!(grid(&conn, r#"select "失效引用" from "读书清单" where id = 1"#)[0], [t(crate::table::calc::BAD_REF)]);
        let utc = |ms: i64| t(&field::iso_utc(ms - zone()));
        assert_eq!(grid(&conn, r#"select _created_at, _updated_at, _created_by, _updated_by, _auto from "读书清单" where id in (2, 3) order by id"#),
            [[utc(T0 + 2000), utc(T0 + 155_554), t("user"), t("agent:读书 2"), Sql::Integer(12)], [utc(T0 + 3000), utc(T0 + 233_331), Sql::Null, Sql::Null, Sql::Integer(13)]]);
        assert_eq!(grid(&conn, r#"select name, type from pragma_table_info('读书清单') where name like '\_%' escape '\' or name = 'id'"#).iter().map(|r| format!("{} {}", text(&r[0]), text(&r[1]))).collect::<Vec<_>>(),
            SYSTEM.map(|(c, d)| format!("{c} {}", d.replace(" PRIMARY KEY", ""))));
        assert_eq!(grid(&conn, "select options from _fields where name = '书名'")[0], [t(r#"{"unique":true}"#)]);
        assert_eq!(grid(&conn, "select table_name, type, description from _fields where name = '页数'")[0], [t("读书清单"), t("number"), t("不含附录")]);
        assert_eq!(grid(&conn, "select type, options from _fields where name = '开始'")[0], [t("date"), t(r#"{"date":"cn","time":true}"#)]);
        assert_eq!(grid(&conn, "select table_name, type from _views where name = '看板'")[0], [t("读书清单"), t("kanban")]);
        assert_eq!(grid(&conn, "select * from _tables order by position"), [[Sql::Integer(base_ids[0]), t("读书清单"), Sql::Integer(0), Sql::Integer(30)], [Sql::Integer(base_ids[1]), t("作者"), Sql::Integer(1), Sql::Integer(14)]]);
        assert_eq!(grid(&conn, "select key, value from _meta where key != 'readme' order by key"), [[t("app"), t("Oh My Notes")], [t("format"), t("2")]]);
        assert!(text(&grid(&conn, "select value from _meta where key = 'readme'")[0][0]).contains("_order"));
        let config: serde_json::Value = serde_json::from_str(&text(&grid(&conn, "select config from _views where name = '在读'")[0][0])).unwrap();
        assert_eq!(config["folded"], serde_json::json!(["", "想读\u{1f}x", "读完"]));
        assert_eq!(config["widths"].as_object().unwrap().values().map(|v| v.to_string()).collect::<HashSet<_>>(), ["300.5", "88.1", "120.0"].map(String::from).into_iter().collect());
    }

    fn whole() -> usize { WHOLE.with(|w| w.replace(0)) }

    #[track_caller]
    fn sync(doc: &mut Doc, path: &Path) {
        save(path, &doc.base, &doc.dirty).unwrap();
        doc.dirty = Dirty::default();
        let got = reload(path);
        if got != doc.base {
            for (a, b) in got.tables.iter().zip(&doc.base.tables) {
                assert_eq!((&a.id, &a.name, &a.fields, &a.views, a.next_auto), (&b.id, &b.name, &b.fields, &b.views, b.next_auto));
                for (x, y) in a.records.iter().zip(&b.records) { assert_eq!(x, y, "in {}", a.name); }
            }
            assert_eq!(got, doc.base);
        }
    }

    #[test]
    fn edits_are_saved_step_by_step() {
        let dir = Tmp::new("steps");
        let path = dir.file("a.sqlite");
        let mut doc = Doc::new(library());
        create(&path, &doc.base).unwrap();
        let (books, authors) = (doc.base.tables[0].id, doc.base.tables[1].id);
        let fid = |doc: &Doc, n: &str| doc.base.tables[0].field_named(n).unwrap().id;
        let (title, pages, state, author) = (fid(&doc, "书名"), fid(&doc, "页数"), fid(&doc, "状态"), fid(&doc, "作者"));
        whole();

        assert!(doc.set_cells(books, vec![(3, title, Value::Text("新名字".into())), (7, pages, Value::Number(12.5)), (3, author, Value::Links(vec![3, 2]))]));
        sync(&mut doc, &path);
        assert!(doc.set_cells(books, vec![(1, title, Value::Empty), (1, pages, Value::Empty)]));
        sync(&mut doc, &path);
        let new = doc.add_records(books, Some(1), 2, &[(title, Value::Text("插进来的".into()))]);
        doc.add_records(books, None, 1, &[]);
        sync(&mut doc, &path);
        assert!(doc.remove_records(books, &[2, new[0]]));
        sync(&mut doc, &path);
        assert!(doc.move_records(books, &[7], 0));
        sync(&mut doc, &path);
        assert!(doc.remove_records(authors, &[1]));
        assert!(doc.undo());
        sync(&mut doc, &path);
        assert_eq!(whole(), 0);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(grid(&conn, r#"select id from "读书清单" order by _order"#).iter().map(|r| int(&r[0]).unwrap()).collect::<Vec<_>>(), doc.base.tables[0].records.iter().map(|r| r.id as i64).collect::<Vec<_>>());
        drop(conn);

        let note = doc.add_field(books, Some(1), "备注", FieldType::Text, FieldOpts::default()).unwrap();
        assert!(doc.set_cells(books, vec![(1, note, Value::Text("好书, 推荐".into())), (3, note, Value::Text("一般".into()))]));
        sync(&mut doc, &path);
        assert_eq!(whole(), 1);
        let mut f = doc.base.tables[0].field(note).unwrap().clone();
        f.ty = FieldType::MultiSelect;
        assert!(doc.change_field(books, f));
        sync(&mut doc, &path);
        let mut f = doc.base.tables[0].field(state).unwrap().clone();
        f.ty = FieldType::Text;
        assert!(doc.change_field(books, f));
        sync(&mut doc, &path);
        let mut f = doc.base.tables[0].field(pages).unwrap().clone();
        f.name = "select".into();
        assert!(doc.change_field(books, f));
        sync(&mut doc, &path);
        assert!(doc.remove_field(books, note));
        assert!(doc.remove_field(books, author));
        sync(&mut doc, &path);
        assert!(doc.undo());
        sync(&mut doc, &path);

        let v = doc.add_view(books, ViewKind::Kanban, "").unwrap();
        assert!(doc.edit_view(books, v, |v| { v.opts.hidden.extend([title, pages]); v.opts.widths.insert(title, 123.25); v.opts.folded.insert("x".into()); }));
        whole();
        sync(&mut doc, &path);
        assert_eq!(whole(), 0);

        assert!(doc.rename_table(books, "order"));
        sync(&mut doc, &path);
        assert!(doc.rename_table(books, "书"));
        assert!(doc.rename_table(authors, "order"));
        sync(&mut doc, &path);
        let t = doc.add_table("新表");
        doc.add_records(t, None, 2, &[]);
        sync(&mut doc, &path);
        assert!(doc.remove_table(authors));
        sync(&mut doc, &path);
        let again = doc.add_table("order");
        assert!(doc.remove_table(t));
        assert!(doc.rename_table(again, "新表"));
        sync(&mut doc, &path);
        while doc.undo() {}
        sync(&mut doc, &path);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(tables(&conn).unwrap().into_iter().filter(|n| user_table(n)).collect::<HashSet<_>>(), ["读书清单", "作者"].map(String::from).into_iter().collect());
        drop(conn);
        let fresh = dir.file("b.sqlite");
        create(&fresh, &doc.base).unwrap();
        assert_eq!(dump(&path), dump(&fresh));
        std::fs::remove_file(&path).unwrap();
        assert!(doc.set_cells(doc.base.tables[0].id, vec![(1, title, Value::Text("又一个名字".into()))]));
        sync(&mut doc, &path);
    }

    #[test]
    fn a_span_of_days_is_kept_in_the_file() {
        let dir = Tmp::new("days");
        let path = dir.file("a.sqlite");
        let mut base = library();
        let f = base.tables[0].fields.iter().find(|f| f.ty == FieldType::Date).unwrap().id;
        let cond = |date: DateRef, value: &str| Cond { field: f, op: FilterOp::Is, value: value.into(), date };
        base.tables[0].views[0].opts.filter.conds = vec![cond(DateRef::Past7, "14"), cond(DateRef::Next7, ""), cond(DateRef::Next7, Cond::NO_DAYS)];
        create(&path, &base).unwrap();
        let got = load(&path).unwrap();
        let conds = &got.tables[0].views[0].opts.filter.conds;
        assert_eq!(*conds, base.tables[0].views[0].opts.filter.conds);
        assert_eq!(conds.iter().map(Cond::days).collect::<Vec<_>>(), [Some("14"), None, Some("-")]);
        let conn = Connection::open(&path).unwrap();
        let config = text(&grid(&conn, &format!("SELECT config FROM _views WHERE id = {}", base.tables[0].views[0].id))[0][0]);
        assert!(config.contains("past7") && !config.contains("past14"), "{config}");
    }

    #[test]
    fn writing_is_stable() {
        let dir = Tmp::new("stable");
        let (a, b) = (dir.file("a.sqlite"), dir.file("b.sqlite"));
        let base = library();
        create(&a, &base).unwrap();
        create(&b, &base.clone()).unwrap();
        assert_eq!(dump(&a), dump(&b));
        assert!(dump(&a).contains("三体"));
        let mut other = base.clone();
        for v in &mut other.tables[0].views {
            let (mut hidden, mut folded): (Vec<_>, Vec<_>) = (v.opts.hidden.drain().collect(), v.opts.folded.drain().collect());
            hidden.reverse();
            folded.reverse();
            v.opts.hidden = hidden.into_iter().collect();
            v.opts.folded = folded.into_iter().collect();
        }
        std::fs::remove_file(&b).unwrap();
        create(&b, &other).unwrap();
        assert_eq!(dump(&a), dump(&b));
        let before = stamp(&a).unwrap();
        save(&a, &base, &Dirty::default()).unwrap();
        assert_eq!(stamp(&a), Some(before));
        assert_eq!(stamp(&a), Some(before));
        let mut doc = Doc::new(base);
        let (t, f) = (doc.base.tables[0].id, doc.base.tables[0].fields[0].id);
        assert!(doc.set_cells(t, vec![(1, f, Value::Text("三体 II".into()))]));
        save(&a, &doc.base, &doc.dirty).unwrap();
        assert_ne!(stamp(&a), Some(before));
        assert_eq!(stamp(&dir.file("missing.sqlite")), None);
    }

    #[test]
    fn edits_by_other_programs_are_read() {
        let dir = Tmp::new("external");
        let path = dir.file("a.sqlite");
        let base = library();
        create(&path, &base).unwrap();
        let before = stamp(&path);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(r#"
            INSERT INTO "读书清单" ("书名", "状态", "标签", "页数", "读完", "开始", "作者", "封面", "评分") VALUES ('外来的书', '弃读', '科幻, 新标签', '1,024', 'yes', '2026/3/4 5:06', '2, 3', 'x/y.png', 'five');
            UPDATE "读书清单" SET "书名" = 12, "页数" = 'many', "读者" = '["小红","小刚"]', "开始" = 1800000000000 WHERE id = 1;
            INSERT INTO "读书清单" (id, "书名", _created_at, _updated_by, _auto) VALUES (9, '带时间的书', '2027-01-15 08:02:03+08:00', 'agent:脚本', 99);
            UPDATE "读书清单" SET _created_at = NULL, _updated_at = 'not a time', _created_by = '', _auto = NULL, "状态" = 3 WHERE id = 3;
            DELETE FROM "读书清单" WHERE id = 2;
            ALTER TABLE "读书清单" ADD COLUMN "备注" TEXT;
            ALTER TABLE "读书清单" ADD COLUMN "_score" INTEGER;
            UPDATE "读书清单" SET "备注" = 'note ' || id, "_score" = id * 2;
            ALTER TABLE "读书清单" DROP COLUMN "条码";
            CREATE TABLE "购物" ("名称" TEXT, "价格" REAL, "买了" BOOLEAN, "日期" TEXT);
            INSERT INTO "购物" VALUES ('牛奶', 12.5, 1, '2026-11-17'), ('面包', 8, 0, '2026-11-18');
            DELETE FROM _views WHERE table_name = '作者';
        "#).unwrap();
        drop(conn);
        assert_ne!(stamp(&path), before);
        let got = load(&path).unwrap();
        assert_eq!(got.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["读书清单", "作者", "购物"]);
        let t = &got.tables[0];
        let f = |n: &str| t.field_named(n).unwrap();
        assert!(t.field_named("条码").is_none());
        assert_eq!(t.fields[t.fields.len() - 2..].iter().map(|f| (f.name.as_str(), f.ty)).collect::<Vec<_>>(), [("备注", FieldType::Text), ("score", FieldType::Number)]);
        assert_eq!(t.fields.len(), base.tables[0].fields.len() + 1);
        assert_eq!(t.records.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 3, 7, 8, 9]);
        let r = t.record(8).unwrap();
        assert_eq!(r.get(f("书名").id), &Value::Text("外来的书".into()));
        assert_eq!(f("状态").opts.options.iter().map(|o| (o.name.as_str(), o.color)).collect::<Vec<_>>(), [("想读", 0), ("在读", 3), ("读完", 6), ("[暂存]", 9), ("3", 4), ("弃读", 5)]);
        assert_eq!(r.get(f("状态").id), &Value::Select(vec![f("状态").option_named("弃读").unwrap().id]));
        assert_eq!(r.get(f("标签").id), &Value::Select(vec![f("标签").option_named("科幻").unwrap().id, f("标签").option_named("新标签").unwrap().id]));
        assert_eq!(r.get(f("页数").id), &Value::Number(1024.));
        assert_eq!(r.get(f("读完").id), &Value::Bool(true));
        assert_eq!(r.get(f("开始").id), &Value::Date(field::date_ms(2026, 3, 4, 5, 6)));
        assert_eq!(r.get(f("作者").id), &Value::Links(vec![2, 3]));
        assert_eq!(r.get(f("封面").id), &Value::Files(vec![super::super::model::Attachment { path: "x/y.png".into(), name: "y.png".into() }]));
        assert_eq!(r.get(f("评分").id), &Value::Empty);
        assert_eq!(r.get(f("备注").id), &Value::Text("note 8".into()));
        assert_eq!(r.get(f("score").id), &Value::Number(16.));
        let fresh = |r: &Record| (field::now() - r.created).abs() < 60_000 && r.modified == r.created;
        assert!(r.auto == 100 && fresh(r) && t.next_auto == r.auto + 1, "after the 99 another program gave");
        assert_eq!((&r.created_by, &r.updated_by), (&None, &None));
        let r = t.record(9).unwrap();
        assert_eq!((r.created, r.modified, r.auto, &r.created_by, r.updated_by.as_deref()), (field::date_ms(2027, 1, 15, 0, 2) + 3000 + zone(), r.created, 99, &None, Some("agent:脚本")));
        let r = t.record(1).unwrap();
        assert_eq!((r.get(f("书名").id), r.get(f("页数").id), r.get(f("开始").id)), (&Value::Text("12".into()), &Value::Empty, &Value::Date(1_800_000_000_000)));
        assert_eq!(r.get(f("读者").id), &Value::Select(vec![f("读者").option_named("小红").unwrap().id, f("读者").option_named("小刚").unwrap().id]));
        assert_eq!((r.created, r.auto), (T0 + 1000, 11));
        let r = t.record(3).unwrap();
        assert_eq!(r.get(f("状态").id), &Value::Select(vec![f("状态").option_named("3").unwrap().id]));
        assert_eq!((r.created, r.modified, r.auto, &r.created_by), (T0 + 3000, T0 + 233_331, 13, &None));
        let t = &got.tables[2];
        assert_eq!(t.fields.iter().map(|f| (f.name.as_str(), f.ty)).collect::<Vec<_>>(), [("名称", FieldType::Text), ("价格", FieldType::Number), ("买了", FieldType::Checkbox), ("日期", FieldType::Date)]);
        assert_eq!(t.records.iter().map(|r| (t.title(r), r.get(t.fields[2].id).clone(), r.id)).collect::<Vec<_>>(), [("牛奶".to_string(), Value::Bool(true), 1), ("面包".to_string(), Value::Empty, 2)]);
        assert_eq!((t.views.len(), t.views[0].kind, t.views[0].opts.frozen, got.tables[1].views.len()), (1, ViewKind::Grid, 0, 1));
        let mut ids: Vec<u64> = got.all_ids().collect();
        assert!(ids.iter().all(|i| (1..ID_LIMIT).contains(i)));
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), got.tables.iter().map(|t| 1 + t.fields.len() + t.views.len() + t.fields.iter().map(|f| f.opts.options.len()).sum::<usize>()).sum::<usize>());
        let mut doc = Doc::new(got);
        let (t, f) = (doc.base.tables[2].id, doc.base.tables[2].fields[0].id);
        assert!(doc.set_cells(t, vec![(2, f, Value::Text("全麦面包".into()))]));
        sync(&mut doc, &path);
        doc.add_records(t, None, 1, &[]);
        whole();
        sync(&mut doc, &path);
        assert_eq!(whole(), 0);
    }

    #[test]
    fn a_plain_sqlite_file_is_a_base() {
        let dir = Tmp::new("plain");
        let path = dir.file("plain.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(r#"
            CREATE TABLE people (name TEXT, age INTEGER, joined DATE, email, vip BOOLEAN, score NUMERIC, team TEXT, blob BLOB);
            INSERT INTO people VALUES ('Ann', 31, '2024-01-05', 'ann@example.com', 1, 9.5, 'red', x'00ff'), ('Bob', 'unknown', '2024-02-06 10:20:30', 'bob@example.com', 0, 7, 'blue', NULL), (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
            DELETE FROM people WHERE name = 'nobody';
            CREATE TABLE "id" ("id" TEXT PRIMARY KEY, "ID2" INT, "_x" TEXT, "x" TEXT, " padded " TEXT);
            INSERT INTO "id" VALUES ('k1', 5, 'under', 'plain', 'p');
            CREATE TABLE codes (code TEXT PRIMARY KEY, label TEXT) WITHOUT ROWID;
            INSERT INTO codes VALUES ('b', 'second'), ('a', 'first');
            CREATE TABLE bare (id INTEGER PRIMARY KEY);
            INSERT INTO bare VALUES (5), (9);
            CREATE TABLE _private (x);
            CREATE VIEW seen AS SELECT name FROM people;
        "#).unwrap();
        drop(conn);
        let got = load(&path).unwrap();
        assert_eq!(got.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["people", "id 2", "codes", "bare"]);
        let t = &got.tables[0];
        use FieldType::*;
        assert_eq!(t.fields.iter().map(|f| (f.name.as_str(), f.ty)).collect::<Vec<_>>(), [("name", Text), ("age", Text), ("joined", Date), ("email", Email), ("vip", Checkbox), ("score", Number), ("team", Text), ("blob", Text)]);
        let cells = |r: &Record| t.fields.iter().map(|f| r.get(f.id).clone()).collect::<Vec<_>>();
        let s = |s: &str| Value::Text(s.into());
        assert_eq!(cells(&t.records[0]), [s("Ann"), s("31"), Value::Date(field::date_ms(2024, 1, 5, 0, 0)), s("ann@example.com"), Value::Bool(true), Value::Number(9.5), s("red"), s("\0\u{fffd}")]);
        assert_eq!(cells(&t.records[1]), [s("Bob"), s("unknown"), Value::Date(field::date_ms(2024, 2, 6, 10, 20) + 30_000), s("bob@example.com"), Value::Empty, Value::Number(7.), s("blue"), Value::Empty]);
        assert!(t.records[2].cells.is_empty());
        assert_eq!((t.records.iter().map(|r| (r.id, r.auto)).collect::<Vec<_>>(), t.next_auto, t.views.len()), (vec![(1, 1), (2, 2), (3, 3)], 4, 1));
        let t = &got.tables[1];
        assert_eq!(t.fields.iter().map(|f| (f.name.as_str(), f.ty)).collect::<Vec<_>>(), [("id 2", Text), ("ID2", Number), ("x 2", Text), ("x", Text), ("padded", Text)]);
        assert_eq!(t.title(&t.records[0]), "k1");
        let t = &got.tables[2];
        assert_eq!(t.records.iter().map(|r| t.title(r)).collect::<Vec<_>>(), ["a", "b"]);
        assert!(t.records.iter().all(|r| (1..ID_LIMIT).contains(&r.id)) && t.records[0].id != t.records[1].id);
        assert_eq!(load(&path).unwrap().tables[2].records.iter().map(|r| r.id).collect::<Vec<_>>(), t.records.iter().map(|r| r.id).collect::<Vec<_>>());
        let again = load(&path).unwrap();
        assert!(again.all_ids().eq(got.all_ids()));
        assert!(got.all_ids().all(|i| (1..ID_LIMIT).contains(&i)) && got.all_ids().collect::<HashSet<_>>().len() == got.all_ids().count());
        let t = &got.tables[3];
        assert_eq!((t.fields.len(), t.fields[0].ty, t.records.iter().map(|r| r.id).collect::<Vec<_>>()), (1, Text, vec![5, 9]));

        let mut doc = Doc::new(got);
        let (t, f) = (doc.base.tables[0].id, doc.base.tables[0].fields[0].id);
        assert!(doc.set_cells(t, vec![(3, f, Value::Text("Cy".into()))]));
        sync(&mut doc, &path);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(tables(&conn).unwrap().into_iter().filter(|n| user_table(n)).collect::<HashSet<_>>(), ["people", "id 2", "codes", "bare"].map(String::from).into_iter().collect());
        assert_eq!(grid(&conn, "select name, _order, age from people order by id").iter().map(|r| (text(&r[0]), text(&r[1]), text(&r[2]))).collect::<Vec<_>>(), [("Ann".into(), "a0".into(), "31".into()), ("Bob".into(), "a1".into(), "unknown".into()), ("Cy".into(), "a2".into(), String::new())]);
        assert!(tables(&conn).unwrap().contains(&"_private".to_string()));
    }

    #[test]
    fn awkward_names_round_trip() {
        let dir = Tmp::new("names");
        let path = dir.file("names.sqlite");
        let mut doc = Doc::new(Base::blank(T0));
        let first = doc.base.tables[0].id;
        let names = ["order", "select", "a\"b", "it's", "有 空格", "中文，标点；", "Group By", "x.y", "[brackets]", "`tick`", "from", "100%", "tab\there", "semi;colon --", "INDEX"];
        for n in names {
            let t = doc.add_table(n);
            assert_eq!(doc.base.table(t).unwrap().name, n);
            for f in names { doc.add_field(t, None, f, FieldType::Text, FieldOpts::default()).unwrap(); }
            let fields: Vec<FieldId> = doc.base.table(t).unwrap().fields.iter().filter(|f| f.ty == FieldType::Text).map(|f| f.id).collect();
            let r = doc.base.table(t).unwrap().records[0].id;
            assert!(doc.set_cells(t, fields.iter().map(|f| (r, *f, Value::Text(format!("{n} / {f}")))).collect()));
        }
        assert!(doc.remove_table(first));
        create(&path, &doc.base).unwrap();
        assert_eq!(reload(&path), doc.base);
        assert_eq!(grid(&Connection::open(&path).unwrap(), r#"select "a""b", "select" from "order" where "a""b" like 'order / %'"#).len(), 1);
        doc.dirty = Dirty::default();
        let ids: Vec<TableId> = doc.base.tables.iter().map(|t| t.id).collect();
        assert!(doc.rename_table(ids[0], "tmp"));
        assert!(doc.rename_table(ids[1], "order"));
        assert!(doc.rename_table(ids[0], "SELECT"));
        assert!(doc.rename_table(ids[2], "A\"B"));
        let f = doc.base.tables[3].fields[5].clone();
        assert!(doc.change_field(ids[3], Field { name: "ORDER by".into(), ..f }));
        sync(&mut doc, &path);
        let mut odd = Base::blank(T0);
        odd.tables[0].name = "数据表".into();
        let again = odd.tables[0].clone();
        odd.tables.push(Table { id: 90, name: "数据表".into(), fields: again.fields.iter().map(|f| Field { id: 300 + f.id, ..f.clone() }).collect(), views: vec![], ..again.clone() });
        odd.tables.push(Table { id: 91, name: "_tables".into(), fields: again.fields.iter().take(4).enumerate().map(|(i, f)| Field { id: 100 + i as u64, name: ["id", "ID", "_meta", ""][i].into(), ..f.clone() }).collect(), views: vec![], ..again });
        let path = dir.file("odd.sqlite");
        create(&path, &odd).unwrap();
        let got = load(&path).unwrap();
        assert_eq!(got.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["数据表", "数据表 2", "tables"]);
        assert_eq!(got.tables[2].fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["id 2", "ID 3", "meta", "字段"]);
        assert_eq!((got.tables[2].records.len(), got.tables[2].views.len()), (5, 1));
    }

    const FORMAT_1: &str = r#"
        CREATE TABLE "书" ("id" INTEGER PRIMARY KEY, "_order" INTEGER, "_meta" TEXT, "书名" TEXT, "作者" TEXT);
        INSERT INTO "书" VALUES (1, 2, '{"c":1000,"m":2000,"auto":1}', '甲', '[1]'), (2, 0, '{"c":1000,"m":2000,"auto":2}', '乙', '[1,2]'), (3, 1, '{"c":1000,"m":2000,"auto":3}', '丙', NULL);
        CREATE TABLE "人" ("id" INTEGER PRIMARY KEY, "_order" INTEGER, "_meta" TEXT, "姓名" TEXT, "书" TEXT);
        INSERT INTO "人" VALUES (1, 0, '{"c":1000,"m":2000,"auto":1}', '张', '[1,2]'), (2, 1, '{"c":1000,"m":2000,"auto":2}', '李', '[2]');
        CREATE TABLE _tables (id INTEGER PRIMARY KEY, name TEXT, position INTEGER, next_rec INTEGER, next_auto INTEGER);
        INSERT INTO _tables VALUES (1, '书', 0, 4, 4), (5, '人', 1, 3, 3);
        CREATE TABLE _fields (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, options TEXT, description TEXT);
        INSERT INTO _fields VALUES (2, 1, '书', '书名', 0, 'text', '{}', ''), (3, 1, '书', '作者', 1, 'link', '{"link_table":5,"back":7}', ''),
            (6, 5, '人', '姓名', 0, 'text', '{}', ''), (7, 5, '人', '书', 1, 'link', '{"link_table":1,"back":3}', '');
        CREATE TABLE _views (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, config TEXT);
        INSERT INTO _views VALUES (4, 1, '书', '表格', 0, 'grid', '{"frozen":1}'), (8, 5, '人', '表格', 0, 'grid', '{"frozen":1}');
        CREATE TABLE _meta (key TEXT PRIMARY KEY, value TEXT);
        INSERT INTO _meta VALUES ('format', '1'), ('app', 'Oh My Note'), ('next_id', '8');
    "#;

    #[test]
    fn a_format_1_file_is_upgraded_in_place() {
        let dir = Tmp::new("format1");
        let path = dir.file("old.sqlite");
        Connection::open(&path).unwrap().execute_batch(FORMAT_1).unwrap();
        let (base, dirty) = load_marked(&path).unwrap();
        let check = |base: &Base| {
            let (books, people) = (&base.tables[0], &base.tables[1]);
            assert_eq!((books.id, people.id), (1, 5));
            assert!(base.all_ids().eq([1, 2, 3, 4, 5, 6, 7, 8]));
            assert_eq!(books.records.iter().map(|r| (r.id, books.title(r))).collect::<Vec<_>>(), [(2, "乙".to_string()), (3, "丙".into()), (1, "甲".into())]);
            assert_eq!(books.records[0].get(3), &Value::Links(vec![1, 2]));
            assert_eq!(people.records.iter().map(|r| (r.id, r.get(7).clone())).collect::<Vec<_>>(), [(1, Value::Links(vec![1, 2])), (2, Value::Links(vec![2]))]);
            assert!(base.tables.iter().all(|t| t.records.windows(2).all(|w| w[0].ord < w[1].ord) && t.records.iter().all(|r| order::valid(&r.ord))));
            assert_eq!((books.next_auto, books.records[2].auto), (4, 1));
            assert!(base.tables.iter().flat_map(|t| &t.records).all(|r| (r.created, r.modified, &r.created_by, &r.updated_by) == (1000, 2000, &None, &None)));
        };
        check(&base);
        assert_eq!(dirty.rows.values().map(|r| r.len()).collect::<Vec<_>>().iter().sum::<usize>(), 5);
        let mut doc = Doc::new(base);
        doc.dirty = dirty;
        sync(&mut doc, &path);
        check(&reload(&path));
        let conn = Connection::open(&path).unwrap();
        assert_eq!(grid(&conn, "select value from _meta where key = 'format'"), [[Sql::Text("2".into())]]);
        assert!(grid(&conn, "select value from _meta where key = 'next_id'").is_empty());
        assert_eq!(grid(&conn, "select name from pragma_table_info('_tables')").iter().map(|r| text(&r[0])).collect::<Vec<_>>(), ["id", "name", "position", "next_auto"]);
        assert_eq!(grid(&conn, r#"select type from pragma_table_info('书') where name = '_order'"#), [[Sql::Text("TEXT".into())]]);
        assert_eq!(grid(&conn, r#"select id from "书" order by _order"#), [[Sql::Integer(2)], [Sql::Integer(3)], [Sql::Integer(1)]]);
        assert_eq!(columns(&conn, "人"), ["id", "_order", "_created_at", "_updated_at", "_created_by", "_updated_by", "_auto", "姓名", "书"]);
        drop(conn);
        let (again, dirty) = load_marked(&path).unwrap();
        assert!(dirty.is_clean());
        assert_eq!(Doc::new(again).base, doc.base);
    }

    fn columns(conn: &Connection, table: &str) -> Vec<String> { grid(conn, &format!("select name from pragma_table_info('{table}')")).iter().map(|r| text(&r[0])).collect() }

    const WITH_META: &str = r#"
        CREATE TABLE "书" ("id" INTEGER PRIMARY KEY, "_order" TEXT, "_meta" TEXT, "书名" TEXT, "编号" INTEGER);
        INSERT INTO "书" VALUES (11, 'a0', '{"created":"2027-01-15 08:02","modified":"2027-01-15 08:05","auto":1,"c":1800000123456,"m":1800000300000}', '甲', 1),
            (22, 'a1', '{"created":"2027-01-15 08:02","modified":"2027-01-16 09:00","auto":2}', '乙', 2), (33, 'a2', NULL, '丙', 7);
        CREATE TABLE _tables (id INTEGER PRIMARY KEY, name TEXT, position INTEGER, next_auto INTEGER);
        INSERT INTO _tables VALUES (101, '书', 0, 8);
        CREATE TABLE _fields (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, options TEXT, description TEXT);
        INSERT INTO _fields VALUES (102, 101, '书', '书名', 0, 'text', '{}', ''), (103, 101, '书', '编号', 1, 'auto_number', '{}', '');
        CREATE TABLE _views (id INTEGER PRIMARY KEY, table_id INTEGER, table_name TEXT, name TEXT, position INTEGER, type TEXT, config TEXT);
        INSERT INTO _views VALUES (104, 101, '书', '表格', 0, 'grid', '{"frozen":1}');
        CREATE TABLE _meta (key TEXT PRIMARY KEY, value TEXT);
        INSERT INTO _meta VALUES ('format', '2'), ('app', 'Oh My Note');
    "#;

    #[test]
    fn row_data_in_meta_moves_to_its_columns() {
        let dir = Tmp::new("with-meta");
        let path = dir.file("a.sqlite");
        Connection::open(&path).unwrap().execute_batch(WITH_META).unwrap();
        let (base, dirty) = load_marked(&path).unwrap();
        let check = |base: &Base| {
            let t = &base.tables[0];
            let got: Vec<_> = t.records.iter().map(|r| (r.id, r.created, r.modified, r.auto, r.created_by.clone(), r.updated_by.clone())).collect();
            assert_eq!(got[..2], [(11, 1_800_000_123_456, 1_800_000_300_000, 1, None, None), (22, field::date_ms(2027, 1, 15, 8, 2), field::date_ms(2027, 1, 16, 9, 0), 2, None, None)]);
            assert_eq!((got[2].0, got[2].3, got[2].2 == got[2].1, t.next_auto), (33, 7, true, 8));
        };
        check(&base);
        assert_eq!(dirty.schema, [101].into_iter().collect());
        let mut doc = Doc::new(base);
        let made = doc.base.tables[0].records[2].created;
        doc.dirty = dirty;
        whole();
        sync(&mut doc, &path);
        assert_eq!(whole(), 1);
        check(&reload(&path));
        assert_eq!(reload(&path).tables[0].records[2].created, made);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(columns(&conn, "书"), ["id", "_order", "_created_at", "_updated_at", "_created_by", "_updated_by", "_auto", "书名", "编号"]);
        assert_eq!(grid(&conn, r#"select _created_at, _created_by, _auto from "书" where id = 11"#), [[Sql::Text(field::iso_utc(1_800_000_123_456 - zone())), Sql::Null, Sql::Integer(1)]]);
        drop(conn);
        let (again, dirty) = load_marked(&path).unwrap();
        assert!(dirty.is_clean());
        assert_eq!(Doc::new(again).base, doc.base);
    }

    #[test]
    fn an_edit_is_stamped_and_undone() {
        let dir = Tmp::new("stamp");
        let path = dir.file("a.sqlite");
        let mut doc = Doc::new(library());
        create(&path, &doc.base).unwrap();
        let (t, f) = (doc.base.tables[0].id, doc.base.tables[0].fields[0].id);
        let row = |path: &Path| grid(&Connection::open(path).unwrap(), r#"select _created_at, _updated_at, _created_by, _updated_by from "读书清单" where id = 3"#).remove(0);
        let before = (doc.base.tables[0].record(3).cloned().unwrap(), row(&path));
        doc.base.writer = Writer("agent:整理".into());
        assert!(doc.set_cells(t, vec![(3, f, Value::Text("改过".into()))]));
        sync(&mut doc, &path);
        let r = doc.base.tables[0].record(3).unwrap();
        assert!((field::now() - r.modified).abs() < 60_000);
        assert_eq!((r.created, &r.created_by, r.updated_by.as_deref()), (before.0.created, &None, Some("agent:整理")));
        let after = row(&path);
        assert_eq!((&after[0], &after[2], &after[3]), (&before.1[0], &Sql::Null, &Sql::Text("agent:整理".into())));
        assert_ne!(after[1], before.1[1]);
        doc.base.writer = Writer::default();
        doc.undo();
        sync(&mut doc, &path);
        assert_eq!((doc.base.tables[0].record(3).unwrap(), row(&path)), (&before.0, before.1.clone()));
        doc.redo();
        sync(&mut doc, &path);
        assert_eq!(row(&path), after);
        let id = doc.add_records(t, None, 1, &[])[0];
        let r = doc.base.tables[0].record(id).unwrap();
        assert_eq!((r.created_by.as_deref(), r.updated_by.as_deref(), r.created), (Some("user"), Some("user"), r.modified));
    }

    #[test]
    fn a_moved_row_is_the_only_one_written() {
        let dir = Tmp::new("move");
        let path = dir.file("a.sqlite");
        let mut doc = Doc::new(library());
        create(&path, &doc.base).unwrap();
        let orders = || grid(&Connection::open(&path).unwrap(), r#"select id, _order from "读书清单" order by id"#).into_iter().map(|r| (int(&r[0]).unwrap(), text(&r[1]))).collect::<HashMap<_, _>>();
        let before = orders();
        let books = doc.base.tables[0].id;
        whole();
        assert!(doc.move_records(books, &[7], 1));
        assert_eq!(doc.dirty.rows[&books], [7].into_iter().collect());
        sync(&mut doc, &path);
        assert_eq!(whole(), 0);
        let after = orders();
        assert_eq!(after.iter().filter(|(id, k)| before[id] != **k).map(|(id, _)| *id).collect::<Vec<_>>(), [7]);
        assert_eq!(doc.base.tables[0].records.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 7, 2, 3]);
        assert!(doc.undo());
        sync(&mut doc, &path);
        assert_eq!(orders(), before);
    }

    #[test]
    fn note_cells_hold_paths() {
        let dir = Tmp::new("notes");
        let path = dir.file("读书.sqlite");
        let mut doc = Doc::new(Base::blank_seeded(T0, 9));
        let t = doc.base.tables[0].id;
        let note = doc.add_field(t, None, "读书笔记", FieldType::Note, FieldOpts::default()).unwrap();
        let pick = doc.add_field(t, None, "状态", FieldType::SingleSelect, FieldOpts::default()).unwrap();
        let rows: Vec<RecId> = doc.base.tables[0].records.iter().map(|r| r.id).collect();
        assert!(doc.set_cells(t, vec![(rows[0], note, Value::Text("三体.xml".into())), (rows[1], note, Value::Text("../别处/球状 闪电.xml".into()))]));
        create(&path, &doc.base).unwrap();
        assert_eq!(reload(&path), doc.base);
        let conn = Connection::open(&path).unwrap();
        assert_eq!(grid(&conn, r#"select "读书笔记" from "未命名数据表" order by _order limit 3"#), [[Sql::Text("三体.xml".into())], [Sql::Text("../别处/球状 闪电.xml".into())], [Sql::Null]]);
        assert_eq!(grid(&conn, "select type from _fields where name = '读书笔记'"), [[Sql::Text("note".into())]]);
        conn.execute_batch(&format!(r#"UPDATE "未命名数据表" SET "读书笔记" = ' 新的.xml ', "状态" = '在读' WHERE id = {}; UPDATE "未命名数据表" SET "状态" = '读完' WHERE id = {};"#, rows[2], rows[3])).unwrap();
        drop(conn);
        let got = load(&path).unwrap();
        assert_eq!(got.tables[0].record(rows[2]).unwrap().get(note), &Value::Text("新的.xml".into()));
        let options = |b: &Base| b.tables[0].field(pick).unwrap().opts.options.clone();
        assert_eq!(options(&got).iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["在读", "读完"]);
        assert_eq!(options(&load(&path).unwrap()), options(&got));
        let mut doc = Doc::new(got);
        assert_eq!(crate::table::csv::plain_text(&doc.base, &doc.base.tables[0]).lines().next(), Some("三体"));
        let copy = doc.duplicate_records(t, &[rows[0]])[0];
        assert!(doc.base.tables[0].record(copy).unwrap().get(note).is_empty());
        assert!(!doc.fill(t, &[rows[0]], &[rows[4]], &[note]));
        assert!(!doc.paste(t, &rows[4..], &[note], &[vec!["x.xml".into()]]));
        let twin = doc.duplicate_field(t, note).unwrap();
        assert!(doc.base.tables[0].records.iter().all(|r| r.get(twin).is_empty()));
    }

    #[test]
    fn bad_ids_are_replaced_the_same_everywhere() {
        let dir = Tmp::new("bad-ids");
        let path = dir.file("a.sqlite");
        create(&path, &library()).unwrap();
        const BIG: u64 = ID_LIMIT + 5;
        Connection::open(&path).unwrap().execute_batch(&format!(r#"
            INSERT INTO "作者" (id, _order, _created_at, _updated_at, "姓名") VALUES ({BIG}, 'a5', '2027-01-15T00:02:03Z', '2027-01-15T00:02:03Z', '大号');
            UPDATE "读书清单" SET "作者" = '[1,{BIG}]' WHERE id = 3;
            UPDATE _tables SET id = {t} WHERE name = '作者';
            UPDATE _fields SET table_id = {t} WHERE table_name = '作者';
            UPDATE _views SET table_id = {t} WHERE table_name = '作者';
            UPDATE _fields SET options = json_set(options, '$.link_table', {t}) WHERE table_name = '读书清单' AND name = '作者';
            UPDATE _fields SET id = {f} WHERE name = '状态';
            UPDATE _views SET config = json_set(config, '$.stack', {f}) WHERE name = '看板';
            UPDATE _fields SET id = 0 WHERE name = '页数';
            UPDATE _views SET id = (SELECT id FROM _fields WHERE name = '书名') WHERE name = '看板';
        "#, t = ID_LIMIT + 7, f = ID_LIMIT + 8)).unwrap();
        let (base, dirty) = load_marked(&path).unwrap();
        assert_eq!(load_marked(&path).unwrap(), (base.clone(), dirty.clone()));
        assert!(base.all_ids().all(|i| (1..ID_LIMIT).contains(&i)) && base.tables.iter().flat_map(|t| &t.records).all(|r| (1..ID_LIMIT).contains(&r.id)));
        let ids: Vec<u64> = base.all_ids().collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
        let (books, people) = (&base.tables[0], &base.tables[1]);
        let f = |n: &str| books.field_named(n).unwrap();
        assert!(people.id < ID_LIMIT && f("作者").opts.link_table == Some(people.id));
        let kanban = books.views.iter().find(|v| v.name == "看板").unwrap();
        assert_eq!(kanban.opts.stack, Some(f("状态").id));
        assert_ne!(kanban.id, f("书名").id);
        let big = people.records.iter().find(|r| people.title(r) == "大号").unwrap().id;
        assert!(big < ID_LIMIT);
        assert_eq!(books.record(3).unwrap().get(f("作者").id), &Value::Links(vec![1, big]));
        assert!(dirty.meta && dirty.rows[&people.id].contains(&big) && dirty.rows[&books.id].contains(&3));
        let mut doc = Doc::new(base);
        doc.dirty = dirty;
        sync(&mut doc, &path);
        let conn = Connection::open(&path).unwrap();
        for sql in [r#"select max(id) from "作者""#, "select max(id) from _tables", "select max(id) from _fields", "select max(id) from _views"] { assert!(int(&grid(&conn, sql)[0][0]).unwrap() < ID_LIMIT as i64, "{sql}"); }
        assert_eq!(grid(&conn, r#"select "作者" from "读书清单" where id = 3"#), [[Sql::Text(format!("[1,{}]", big))]]);
        drop(conn);
        assert!(load_marked(&path).unwrap().1.is_clean());
    }

    #[test]
    fn keys_that_clash_are_mended() {
        let dir = Tmp::new("clash");
        let path = dir.file("a.sqlite");
        create(&path, &library()).unwrap();
        Connection::open(&path).unwrap().execute_batch(r#"
            UPDATE "读书清单" SET _order = (SELECT _order FROM "读书清单" WHERE id = 2) WHERE id = 7;
            INSERT INTO "读书清单" ("书名") VALUES ('外来的');
        "#).unwrap();
        let (base, dirty) = load_marked(&path).unwrap();
        let t = &base.tables[0];
        assert_eq!(t.records.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 7, 3, 8]);
        assert!(t.records.windows(2).all(|w| w[0].ord < w[1].ord));
        assert_eq!(dirty.rows[&t.id], [7, 8].into_iter().collect());
        let mut doc = Doc::new(base);
        doc.dirty = dirty;
        sync(&mut doc, &path);
        assert!(load_marked(&path).unwrap().1.is_clean());
    }

    #[test]
    fn dates_keep_their_seconds() {
        for ms in [0, 59_999, 60_000, -1, -86_400_000, T0, field::date_ms(2026, 11, 17, 0, 0), field::date_ms(2026, 11, 17, 23, 59) + 59_000, *DATES.start(), *DATES.end()] {
            assert_eq!(text_date(&date_text(ms)), Some(ms), "{}", date_text(ms));
            assert!(matches!(date(ms), Sql::Text(_)));
        }
        assert_eq!((*DATES.start(), *DATES.end()), (field::date_ms(1000, 1, 1, 0, 0), field::date_ms(9999, 12, 31, 23, 59) + 59_999));
        assert_eq!(date_text(field::date_ms(2026, 11, 17, 0, 0)), "2026-11-17");
        assert_eq!(date_text(field::date_ms(2026, 11, 17, 9, 5) + 7_000), "2026-11-17 09:05:07");
        assert_eq!(date_text(field::date_ms(2026, 11, 17, 0, 0) + 7_089), "2026-11-17 00:00:07.089");
        assert_eq!(text_date("2026-11-17T09:05:07.5Z"), Some(field::date_ms(2026, 11, 17, 9, 5) + 7_500));
        assert_eq!(text_date("nonsense"), None);
        assert_eq!(date(DATES.end() + 1), Sql::Integer(DATES.end() + 1));
        assert_eq!(text_date(&(DATES.start() - 1).to_string()), Some(DATES.start() - 1));
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
        fn below(&mut self, n: usize) -> usize { if n == 0 { 0 } else { (self.next() % n as u64) as usize } }
        fn chance(&mut self, of: usize) -> bool { self.below(of) == 0 }
        fn pick<T: Clone>(&mut self, xs: &[T]) -> Option<T> { if xs.is_empty() { None } else { Some(xs[self.below(xs.len())].clone()) } }
    }

    const NAMES: &[&str] = &["名称", "select", "order", "has space", "引\"号", "a'b", "where", "列", "Group", "x.y", "百分比%", "ID", "任务", "表 一"];
    const TEXTS: &[&str] = &["甲", "hello world", "a, b", "[1]", "[\"x\"]", "line\nbreak", "'q' \"dq\"", " lead", "123", "2026-01-02", "true", "￥1,200.5", "🙂", "红", "0"];

    fn random_value(rng: &mut Rng, base: &Base, f: &Field) -> Value {
        use FieldType::*;
        if rng.chance(6) { return Value::Empty; }
        match f.ty {
            t if t.textual() => Value::Text(rng.pick(TEXTS).unwrap().to_string()),
            Number | Currency => Value::Number(rng.pick(&[0., 1., -2., 3.25, 1e20, -0.001, 1234567., 0.1 + 0.2]).unwrap()),
            Progress => Value::Number(rng.below(101) as f64 / 100.),
            Rating => Value::Number(1. + rng.below(5) as f64),
            Checkbox => Value::Bool(true),
            Date => Value::Date(field::date_ms(1960 + rng.below(80) as i64, 1 + rng.below(12) as u32, 1 + rng.below(28) as u32, rng.below(24) as u32, rng.below(60) as u32) + if rng.chance(4) { rng.below(60_000) as i64 } else { 0 }),
            SingleSelect => rng.pick(&f.opts.options).map(|o| Value::Select(vec![o.id])).unwrap_or_default(),
            MultiSelect | Person => { let mut ids: Vec<OptId> = f.opts.options.iter().map(|o| o.id).filter(|_| rng.chance(2)).collect(); if rng.chance(2) { ids.reverse(); } Value::Select(ids) }
            Link => {
                let ids: Vec<RecId> = f.opts.link_table.and_then(|t| base.table(t)).map(|t| t.records.iter().map(|r| r.id).collect()).unwrap_or_default();
                Value::Links((0..rng.below(3)).filter_map(|_| rng.pick(&ids)).collect::<HashSet<_>>().into_iter().collect())
            }
            Attachment => Value::Files((0..1 + rng.below(2)).map(|i| super::super::model::Attachment { path: format!(".assets/{i}.png"), name: format!("图 \"{i}\".png") }).collect()),
            _ => Value::Empty,
        }
    }

    fn random_opts(rng: &mut Rng, doc: &mut Doc, tid: TableId, ty: FieldType) -> FieldOpts {
        use FieldType::*;
        let mut o = field::default_opts(ty);
        let tables: Vec<TableId> = doc.base.tables.iter().map(|t| t.id).collect();
        match ty {
            SingleSelect | MultiSelect | Person => for n in ["红", "绿", "蓝, 靛", "[紫]"].iter().take(1 + rng.below(4)) { o.options.push(SelectOption { id: doc.base.new_id(), name: n.to_string(), color: rng.below(10) as u8 }); },
            Link => { o.link_table = rng.pick(&tables); o.single = rng.chance(3); if rng.chance(2) { o.back = Some(0); } }
            Lookup => {
                let t = doc.base.table(tid).unwrap();
                let links: Vec<&Field> = t.fields.iter().filter(|f| f.ty == Link).collect();
                if let Some(via) = rng.pick(&links) {
                    o.via = Some(via.id);
                    o.target = via.opts.link_table.and_then(|t| doc.base.table(t)).and_then(|t| rng.pick(&t.fields)).map(|f| f.id);
                }
                o.rollup = rng.pick(Rollup::ALL).unwrap();
            }
            Formula => o.formula = rng.pick(&["1+2", "{名称}", "", "((", "\"a\" & \"b\""]).unwrap().to_string(),
            AutoNumber => o.prefix = rng.pick(&["", "N-"]).unwrap().to_string(),
            Date => { o.time = rng.chance(2); o.date = rng.pick(DateFmt::ALL).unwrap(); }
            Number => { o.precision = rng.pick(&[None, Some(0), Some(2)]).unwrap(); }
            _ => {}
        }
        o
    }

    fn step(doc: &mut Doc, rng: &mut Rng) {
        let tables: Vec<TableId> = doc.base.tables.iter().map(|t| t.id).collect();
        let tid = rng.pick(&tables).unwrap();
        let t = doc.base.table(tid).unwrap();
        let recs: Vec<RecId> = t.records.iter().map(|r| r.id).collect();
        let fields: Vec<FieldId> = t.fields.iter().map(|f| f.id).collect();
        let views: Vec<ViewId> = t.views.iter().map(|v| v.id).collect();
        let some = |rng: &mut Rng, n: usize| -> Vec<RecId> { (0..1 + rng.below(n)).filter_map(|_| rng.pick(&recs)).collect() };
        match rng.below(22) {
            0..=5 => {
                let cells: Vec<(RecId, FieldId, Value)> = (0..1 + rng.below(6)).filter_map(|_| {
                    let (r, f) = (rng.pick(&recs)?, t.field(rng.pick(&fields)?)?);
                    Some((r, f.id, random_value(rng, &doc.base, f)))
                }).collect();
                doc.set_cells(tid, cells);
            }
            6 | 7 => {
                let at = if rng.chance(2) { None } else { Some(rng.below(recs.len() + 1)) };
                let with: Vec<(FieldId, Value)> = rng.pick(&fields).and_then(|f| t.field(f)).map(|f| (f.id, random_value(rng, &doc.base, f))).into_iter().collect();
                if recs.len() < 40 { doc.add_records(tid, at, 1 + rng.below(3), &with); }
            }
            8 => { let ids = some(rng, 3); doc.remove_records(tid, &ids); }
            9 => { let ids = some(rng, 3); doc.move_records(tid, &ids, rng.below(recs.len() + 1)); }
            10 => { let ids = some(rng, 2); doc.duplicate_records(tid, &ids); }
            11 | 12 => {
                let ty = rng.pick(FieldType::ALL).unwrap();
                let opts = random_opts(rng, doc, tid, ty);
                let at = if rng.chance(2) { None } else { Some(rng.below(fields.len() + 1)) };
                if fields.len() < 16 { doc.add_field(tid, at, rng.pick(NAMES).unwrap(), ty, opts); }
            }
            13 | 14 => {
                let Some(mut f) = rng.pick(&fields).and_then(|f| t.field(f)).cloned() else { return };
                match rng.below(5) {
                    0 => f.name = rng.pick(NAMES).unwrap().to_string(),
                    1 => {
                        let ty = rng.pick(FieldType::ALL).unwrap();
                        let options = std::mem::take(&mut f.opts.options);
                        f.opts = random_opts(rng, doc, tid, ty);
                        if ty.select() && f.ty.select() { f.opts.options = options; }
                        if f.opts.back == Some(0) { f.opts.back = None; }
                        f.ty = ty;
                    }
                    2 if f.ty.select() => { let id = doc.base.new_id(); f.opts.options.push(SelectOption { id, name: format!("选项 {id}"), color: rng.below(10) as u8 }); }
                    3 if f.ty.select() && !f.opts.options.is_empty() => { f.opts.options.remove(rng.below(f.opts.options.len())); }
                    _ => { f.desc = rng.pick(TEXTS).unwrap().to_string(); f.opts.default = rng.pick(&["", "1", "now"]).unwrap().to_string(); }
                }
                doc.change_field(tid, f);
            }
            15 => { if let Some(f) = rng.pick(&fields) { doc.remove_field(tid, f); } }
            16 => { if views.len() < 5 { doc.add_view(tid, rng.pick(ViewKind::ALL).unwrap(), rng.pick(&["", "视图", "it's \"mine\""]).unwrap()); } }
            17 => {
                let (vid, f, g) = (rng.pick(&views).unwrap(), rng.pick(&fields).unwrap(), rng.pick(&fields).unwrap());
                let (what, n) = (rng.below(12), rng.below(400));
                doc.edit_view(tid, vid, |v| {
                    let o = &mut v.opts;
                    match what {
                        0 => { if !o.hidden.remove(&f) { o.hidden.insert(f); o.hidden.insert(g); } }
                        1 => { o.widths.insert(f, 60. + n as f32 / 3.); if !o.nowrap.remove(&g) { o.nowrap.insert(g); } }
                        2 => { o.frozen = n % 4; o.row_height = RowHeight::ALL[n % 4]; }
                        3 => o.sorts.push(SortBy { field: f, desc: n % 2 == 0 }),
                        4 => o.groups = vec![SortBy { field: f, desc: n % 2 == 0 }],
                        5 => { o.filter.all = n % 2 == 0; o.filter.conds.push(Cond { field: f, op: FilterOp::Contains, value: TEXTS[n % TEXTS.len()].into(), date: DateRef::ALL[n % DateRef::ALL.len()] }); }
                        6 => { o.stats.insert(f, if n % 2 == 0 { Stat::Count } else { Stat::Sum }); }
                        7 => o.colors.push(ColorRule { filter: Filter { all: true, conds: vec![Cond { field: f, op: FilterOp::NotEmpty, value: String::new(), date: DateRef::Exact }] }, color: (n % 10) as u8 }),
                        8 => { o.stack = Some(f); o.cover = Some(g); o.date = Some(f); o.end = Some(g); }
                        9 => { o.folded.insert(TEXTS[n % TEXTS.len()].into()); o.folded.insert(format!("{n}\u{1f}x")); }
                        10 => o.order = vec![g, f],
                        _ => v.name = format!("视图 {n}"),
                    }
                });
            }
            18 => { doc.rename_table(tid, rng.pick(NAMES).unwrap()); }
            19 => { if tables.len() < 4 { doc.add_table(rng.pick(NAMES).unwrap()); } else { doc.remove_table(tid); } }
            20 => { doc.undo(); }
            _ => { if rng.chance(2) { doc.redo(); } else { doc.undo(); doc.undo(); } }
        }
    }

    #[test]
    fn random_edits_save_and_load() {
        let seeds: u64 = std::env::var("FDL_FUZZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        let dir = Tmp::new("random");
        for seed in std::env::var("FDL_FUZZ_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(0)..seeds {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let path = dir.file(&format!("{seed}.sqlite"));
            let mut doc = Doc::new(if seed % 2 == 0 { library() } else { Base::blank_seeded(T0, seed) });
            doc.base.ids = IdGen::seeded(seed);
            create(&path, &doc.base).unwrap();
            for i in 0..60 {
                step(&mut doc, &mut rng);
                if rng.chance(3) || i == 59 {
                    let what = format!("seed {seed}, step {i}");
                    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sync(&mut doc, &path)));
                    if let Err(e) = caught { eprintln!("{what}"); std::panic::resume_unwind(e); }
                }
            }
            let fresh = dir.file("fresh.sqlite");
            let _ = std::fs::remove_file(&fresh);
            create(&fresh, &doc.base).unwrap();
            save(&path, &doc.base, &Dirty { meta: true, ..Default::default() }).unwrap();
            let (patched, whole) = (dump(&path), dump(&fresh));
            if let Some((a, b)) = patched.lines().zip(whole.lines()).find(|(a, b)| a != b) { panic!("seed {seed}: the patched file has\n{a}\nwhere a fresh one has\n{b}"); }
            assert_eq!(patched.len(), whole.len(), "seed {seed}");
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    #[ignore]
    fn large_tables_are_quick() {
        let dir = Tmp::new("large");
        let path = dir.file("large.sqlite");
        let base = crate::table::sample::large(100_000);
        let cols = base.tables[0].fields.len();
        let t = std::time::Instant::now();
        create(&path, &base).unwrap();
        println!("create 100000 × {cols}: {:?} ({:.1} MB)", t.elapsed(), std::fs::metadata(&path).unwrap().len() as f64 / 1e6);
        let t = std::time::Instant::now();
        let got = load(&path).unwrap();
        println!("load: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let mut doc = Doc::new(got);
        println!("Doc::new: {:?}", t.elapsed());
        assert_eq!(doc.base, Doc::new(base).base);
        let (tid, f) = (doc.base.tables[0].id, doc.base.tables[0].fields[0].id);
        assert!(doc.set_cells(tid, (0..100).map(|i| (1 + i * 997, f, Value::Text(format!("改过 {i}")))).collect()));
        let t = std::time::Instant::now();
        save(&path, &doc.base, &doc.dirty).unwrap();
        println!("save 100 changed rows: {:?}", t.elapsed());
        doc.dirty = Dirty::default();
        doc.add_records(tid, Some(50_000), 1, &[]);
        let t = std::time::Instant::now();
        save(&path, &doc.base, &doc.dirty).unwrap();
        println!("save a row inserted in the middle: {:?}", t.elapsed());
        doc.dirty = Dirty::default();
        assert!(doc.move_records(tid, &[doc.base.tables[0].records[10].id], 70_000));
        let t = std::time::Instant::now();
        save(&path, &doc.base, &doc.dirty).unwrap();
        println!("save a row moved: {:?}", t.elapsed());
        doc.dirty = Dirty::default();
        assert!(doc.run(vec![BaseOp::Table(tid, Op::MoveField { id: doc.base.tables[0].fields[3].id, to: 1 })]));
        let t = std::time::Instant::now();
        save(&path, &doc.base, &doc.dirty).unwrap();
        println!("save after a column moved (the table rewritten): {:?}", t.elapsed());
        let t = std::time::Instant::now();
        assert!(stamp(&path).is_some());
        println!("stamp: {:?}", t.elapsed());
        assert_eq!(reload(&path), doc.base);
    }

    #[test]
    fn view_opts_round_trip_and_compat() {
        let dir = Tmp::new("view-opts");
        let path = dir.file("views.sqlite");
        let mut doc = Doc::new(Base::blank_seeded(T0, 99));
        let tid = doc.base.tables[0].id;
        let (f0, f1, f2) = (doc.base.tables[0].fields[0].id, doc.base.tables[0].fields[1].id, doc.base.tables[0].fields[2].id);
        let d1 = doc.add_field(tid, None, "开始", FieldType::Date, field::default_opts(FieldType::Date)).unwrap();
        let d2 = doc.add_field(tid, None, "结束", FieldType::Date, field::default_opts(FieldType::Date)).unwrap();
        let gantt = doc.add_view(tid, ViewKind::Gantt, "排期").unwrap();
        assert!(doc.edit_view(tid, gantt, |v| v.opts.scale = GanttScale::Month));
        let form = doc.add_view(tid, ViewKind::Form, "收集").unwrap();
        assert!(doc.edit_view(tid, form, |v| {
            v.opts.required = [f2, f0, f1].into_iter().collect();
            v.opts.form_desc = "提交新需求".into();
        }));
        create(&path, &doc.base).unwrap();
        let loaded = reload(&path);
        assert_eq!(loaded, doc.base);
        let conn = Connection::open(&path).unwrap();
        let grid_cfg: serde_json::Value = serde_json::from_str(&text(&grid(&conn, "select config from _views where type = 'grid'")[0][0])).unwrap();
        assert!(grid_cfg.get("scale").is_none() && grid_cfg.get("required").is_none() && grid_cfg.get("form_desc").is_none());
        let gantt_cfg: serde_json::Value = serde_json::from_str(&text(&grid(&conn, "select config from _views where name = '排期'")[0][0])).unwrap();
        assert_eq!((gantt_cfg["scale"].as_str(), gantt_cfg["date"].as_u64(), gantt_cfg["end"].as_u64()), (Some("month"), Some(d1), Some(d2)));
        let form_cfg: serde_json::Value = serde_json::from_str(&text(&grid(&conn, "select config from _views where name = '收集'")[0][0])).unwrap();
        let mut sorted = vec![f0, f1, f2];
        sorted.sort_unstable();
        assert_eq!(form_cfg["required"], serde_json::json!(sorted));
        assert_eq!(form_cfg["form_desc"], serde_json::json!("提交新需求"));
        conn.execute("UPDATE _views SET config = '{}' WHERE type = 'grid'", []).unwrap();
        drop(conn);
        let compat = load(&path).unwrap();
        let g = compat.tables[0].views.iter().find(|v| v.kind == ViewKind::Grid).unwrap();
        assert_eq!((g.opts.scale, g.opts.required.is_empty(), g.opts.form_desc.is_empty()), (GanttScale::Week, true, true));
    }

    #[test]
    fn record_body_lazy_creation_migration_undo_and_shared_reload() {
        let dir = Tmp::new("bodies");
        let path = dir.file("legacy.sqlite");
        let mut doc = Doc::new(library());
        create(&path, &doc.base).unwrap();
        let (books, authors) = (doc.base.tables[0].id, doc.base.tables[1].id);
        let conn = Connection::open(&path).unwrap();
        assert!(!tables(&conn).unwrap().contains(&"_record_bodies".to_string()));
        drop(conn);

        assert!(!doc.set_record_body(books, 1, None));
        assert!(!doc.set_record_body(books, 1, Some("   ")));
        assert!(!doc.set_record_body(books, 1, Some("<title></title><p>  </p>")));
        assert!(doc.dirty.is_clean());
        assert!(!doc.has_record_body(books, 1));
        assert_eq!(doc.get_record_body(books, 1), None);

        whole();
        assert!(doc.set_record_body(books, 1, Some("<title></title><p>Book body one</p>")));
        assert!(doc.set_record_body(authors, 1, Some("<title></title><p>Author bio one</p>")));
        assert!(doc.has_record_body(books, 1) && doc.has_record_body(authors, 1));
        sync(&mut doc, &path);
        assert_eq!(whole(), 0);
        let conn = Connection::open(&path).unwrap();
        assert!(tables(&conn).unwrap().contains(&"_record_bodies".to_string()));
        assert_eq!(grid(&conn, "SELECT count(*) FROM _record_bodies")[0][0], Sql::Integer(2));
        drop(conn);

        let before_stamp = stamp(&path);
        let mut other_view = Doc::new(load(&path).unwrap());
        assert_eq!(other_view.get_record_body(books, 1), Some("<title></title><p>Book body one</p>"));
        assert_eq!(other_view.get_record_body(authors, 1), Some("<title></title><p>Author bio one</p>"));
        assert!(other_view.set_record_body(books, 1, Some("<title></title><p>Updated from sidebar</p>")));
        save(&path, &other_view.base, &other_view.dirty).unwrap();
        assert_ne!(stamp(&path), before_stamp);
        let reloaded = load(&path).unwrap();
        assert_eq!(reloaded.table(books).unwrap().record(1).unwrap().body_text(), Some("<title></title><p>Updated from sidebar</p>"));

        let mut dup_doc = Doc::new(reloaded);
        let copied = dup_doc.duplicate_records(books, &[1]);
        assert_eq!(dup_doc.get_record_body(books, copied[0]), Some("<title></title><p>Updated from sidebar</p>"));
        assert!(dup_doc.remove_records(books, &[copied[0]]));
        sync(&mut dup_doc, &path);
        assert!(dup_doc.undo());
        assert_eq!(dup_doc.get_record_body(books, copied[0]), Some("<title></title><p>Updated from sidebar</p>"));
        sync(&mut dup_doc, &path);

        assert!(dup_doc.set_record_body(books, 1, None));
        assert!(dup_doc.set_record_body(books, copied[0], Some("<title></title><p></p>")));
        assert!(dup_doc.set_record_body(authors, 1, Some("")));
        sync(&mut dup_doc, &path);
        let conn = Connection::open(&path).unwrap();
        assert!(!tables(&conn).unwrap().contains(&"_record_bodies".to_string()));
        drop(conn);
        assert!(dup_doc.undo());
        assert_eq!(dup_doc.get_record_body(authors, 1), Some("<title></title><p>Author bio one</p>"));

        let legacy_path = dir.file("single-col-bodies.sqlite");
        let base_only = Base::blank_seeded(T0, 17);
        let tid = base_only.tables[0].id;
        let rid = base_only.tables[0].records[0].id;
        create(&legacy_path, &base_only).unwrap();
        let conn = Connection::open(&legacy_path).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE _record_bodies (rec_id TEXT PRIMARY KEY, body_xml TEXT, updated_at INTEGER);
             INSERT INTO _record_bodies VALUES ('{rid}', '<title></title><p>Migrated body</p>', 123456);"
        )).unwrap();
        drop(conn);
        let migrated = load(&legacy_path).unwrap();
        assert_eq!(migrated.table(tid).unwrap().record(rid).unwrap().body_text(), Some("<title></title><p>Migrated body</p>"));
        assert_eq!(migrated.table(tid).unwrap().record(rid).unwrap().body_updated, Some(123456));

        let mut base_m = Base::blank_seeded(T0, 31);
        let mt = base_m.tables[0].id;
        let mr = base_m.tables[0].records[0].id;
        base_m.table_mut(mt).unwrap().record_mut(mr).unwrap().body = Some("<title></title>\n<p>Line A</p>\n<p>Line B</p>\n".into());
        let mut ours = base_m.clone();
        let mut theirs = base_m.clone();
        ours.table_mut(mt).unwrap().record_mut(mr).unwrap().body = Some("<title></title>\n<p>Line A ours</p>\n<p>Line B</p>\n".into());
        theirs.table_mut(mt).unwrap().record_mut(mr).unwrap().body = Some("<title></title>\n<p>Line A</p>\n<p>Line B theirs</p>\n".into());
        let conflicts = crate::table::merge_record_bodies(&base_m, &mut ours, &theirs);
        assert!(conflicts.is_empty());
        let merged_txt = body_plain_text(ours.table(mt).unwrap().record(mr).unwrap().body_text().unwrap());
        assert!(merged_txt.contains("Line A ours") && merged_txt.contains("Line B theirs"), "{merged_txt}");
    }

    #[test]
    fn z8_deleted_body_remove_undo_save_does_not_resurrect_on_disk() {
        let dir = Tmp::new("z8-body");
        let path = dir.file("z8.sqlite");
        let mut doc = Doc::new(Base::blank_seeded(T0, 41));
        let tid = doc.base.tables[0].id;
        let r1 = doc.base.tables[0].records[0].id;
        let r2 = doc.base.tables[0].records[1].id;
        assert!(doc.set_record_body(tid, r1, Some("<title></title><p>Body 1</p>")));
        assert!(doc.set_record_body(tid, r2, Some("<title></title><p>Body 2</p>")));
        create(&path, &doc.base).unwrap();
        doc.dirty = Dirty::default();

        assert!(doc.set_record_body(tid, r1, None));
        assert!(doc.remove_records(tid, &[r1]));
        assert!(doc.undo());
        assert_eq!(doc.get_record_body(tid, r1), None);
        assert_eq!(doc.get_record_body(tid, r2), Some("<title></title><p>Body 2</p>"));

        save(&path, &doc.base, &doc.dirty).unwrap();
        doc.dirty = Dirty::default();
        let reloaded = load(&path).unwrap();
        assert_eq!(reloaded.table(tid).unwrap().record(r1).unwrap().body_text(), None);
        assert_eq!(reloaded.table(tid).unwrap().record(r2).unwrap().body_text(), Some("<title></title><p>Body 2</p>"));
    }

    #[test]
    fn c2_18_patch_preserves_concurrent_rows_and_advances_next_auto() {
        let dir = Tmp::new("c2-18");
        let path = dir.file("concurrent.sqlite");
        let mut doc = Doc::new(library());
        create(&path, &doc.base).unwrap();
        doc.dirty = Dirty::default();
        let books = doc.base.tables[0].id;
        let title = doc.base.tables[0].fields[0].id;

        let conn = Connection::open(&path).unwrap();
        conn.execute(
            r#"INSERT INTO "读书清单" (id, _order, _created_at, _updated_at, _auto, "书名") VALUES (999, 'z9', '2027-01-15T00:02:03Z', '2027-01-15T00:02:03Z', 500, '并发新书')"#,
            [],
        ).unwrap();
        drop(conn);

        whole();
        assert!(doc.set_cells(books, vec![(1, title, Value::Text("三体·改".into()))]));
        save(&path, &doc.base, &doc.dirty).unwrap();
        assert_eq!(whole(), 0);

        let reloaded = load(&path).unwrap();
        let t = reloaded.table(books).unwrap();
        assert_eq!(t.record(1).unwrap().get(title), &Value::Text("三体·改".into()));
        assert_eq!(t.record(999).unwrap().get(title), &Value::Text("并发新书".into()));
        assert!(t.next_auto >= 501);
        let conn = Connection::open(&path).unwrap();
        assert!(int(&grid(&conn, &format!("SELECT next_auto FROM _tables WHERE id = {books}"))[0][0]).unwrap() >= 501);
    }

    #[test]
    fn c2_17_atomic_create_and_wal_aware_stamp() {
        let dir = Tmp::new("c2-17-wal");
        let path = dir.file("wal.sqlite");
        let base = library();
        create(&path, &base).unwrap();
        let entries: Vec<String> = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(entries, vec!["wal.sqlite"]);

        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;").unwrap();
        let before = stamp(&path).unwrap();
        conn.execute(r#"UPDATE "读书清单" SET "书名" = 'WAL 更新' WHERE id = 1"#, []).unwrap();
        let mut wal_path = path.as_os_str().to_os_string();
        wal_path.push("-wal");
        assert!(Path::new(&wal_path).exists());
        let after = stamp(&path).unwrap();
        assert_ne!(before, after);
        drop(conn);
    }

    #[test]
    fn stable_ids_remaps_zero_and_sub_limit_duplicate_ids() {
        let dir = Tmp::new("stable-zero-dup");
        let path = dir.file("ids.sqlite");
        let base = library();
        let books_id = base.tables[0].id;
        create(&path, &base).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(r#"
            UPDATE _fields SET id = 0 WHERE table_name = '读书清单' AND name = '状态';
            UPDATE _views SET config = json_set(config, '$.stack', 0) WHERE table_name = '读书清单' AND name = '看板';
            UPDATE _fields SET id = {books_id} WHERE table_name = '作者' AND name = '作品';
            UPDATE _fields SET options = json_set(options, '$.back', {books_id}) WHERE table_name = '读书清单' AND name = '作者';
        "#)).unwrap();
        drop(conn);

        let (loaded, dirty) = load_marked(&path).unwrap();
        assert!(dirty.meta);
        let books = &loaded.tables[0];
        let authors = &loaded.tables[1];
        let state = books.field_named("状态").unwrap();
        assert!((1..ID_LIMIT).contains(&state.id));
        let kanban = books.views.iter().find(|v| v.name == "看板").unwrap();
        assert_eq!(kanban.opts.stack, Some(state.id));
        let works = authors.field_named("作品").unwrap();
        assert_ne!(works.id, books.id);
        let author_link = books.field_named("作者").unwrap();
        assert_eq!(author_link.opts.back, Some(works.id));
        assert_eq!(author_link.opts.link_table, Some(authors.id));
    }
}
