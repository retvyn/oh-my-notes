use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::fmt::Write as _;

const MAX_SHEETS: usize = 24;
const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 64;
const MAX_ZIP_ENTRY: usize = 32 << 20;
const OLE2_MAGIC: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub numeric: bool,
    pub colspan: u32,
    pub rowspan: u32,
    pub covered: bool,
}

impl Cell {
    fn value(text: String, numeric: bool) -> Self {
        Cell { text, numeric, colspan: 1, rowspan: 1, covered: false }
    }
    fn empty() -> Self {
        Cell { text: String::new(), numeric: false, colspan: 1, rowspan: 1, covered: false }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<Cell>>,
    pub ncols: usize,
    pub truncated_rows: bool,
    pub truncated_cols: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
}

fn ext_lower(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn prefers_local_html_preview(name: &str, bytes: &[u8]) -> bool {
    let ext = ext_lower(name);
    match ext.as_str() {
        "ods" | "et" | "tsv" => true,
        "csv" => !is_utf8_or_utf16(bytes),
        "xls" | "xlt" => !bytes.starts_with(OLE2_MAGIC),
        "xlsx" | "xlsm" | "xltx" | "xltm" => {
            if !bytes.starts_with(ZIP_MAGIC) {
                return true;
            }
            let Some(mut zip) = ZipReader::open(bytes) else { return true };
            if !zip.contains("[Content_Types].xml") {
                return true;
            }
            if let Some(rels) = zip.read("_rels/.rels")
                && std::str::from_utf8(&rels).is_ok_and(|s| s.contains("purl.oclc.org/ooxml"))
            {
                return true;
            }
            if let Some(wb) = zip.read("xl/workbook.xml")
                && std::str::from_utf8(&wb).is_ok_and(|s| s.contains("purl.oclc.org/ooxml"))
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

pub fn parse_bytes(name: &str, bytes: &[u8]) -> Option<Workbook> {
    parse_bytes_with_decode(name, bytes, |_| None)
}

pub fn parse_bytes_with_decode(
    name: &str,
    bytes: &[u8],
    legacy_decode: impl Fn(&[u8]) -> Option<String>,
) -> Option<Workbook> {
    if bytes.is_empty() {
        return None;
    }
    let ext = ext_lower(name);
    if bytes.starts_with(ZIP_MAGIC)
        && let Some(mut zip) = ZipReader::open(bytes)
    {
        if zip.contains("content.xml") && (ext == "ods" || !zip.contains("xl/workbook.xml"))
            && let Some(wb) = parse_ods(&mut zip)
        {
            return Some(wb);
        }
        if let Some(wb) = parse_ooxml(&mut zip) {
            return Some(wb);
        }
        if let Some(wb) = parse_ods(&mut zip) {
            return Some(wb);
        }
    }
    if bytes.starts_with(OLE2_MAGIC)
        && let Some(wb) = parse_biff8(bytes)
    {
        return Some(wb);
    }
    let text = decode_text(bytes, &legacy_decode)?;
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let head: String = trimmed.chars().take(512).collect();
    let head_lower = head.to_ascii_lowercase();
    if (head_lower.contains("<workbook") || head_lower.contains("urn:schemas-microsoft-com:office:spreadsheet"))
        && let Some(wb) = parse_spreadsheetml(trimmed)
    {
        return Some(wb);
    }
    if (head_lower.starts_with("<!doctype")
        || head_lower.starts_with("<html")
        || head_lower.starts_with("<meta")
        || head_lower.starts_with("<head")
        || head_lower.starts_with("<style")
        || head_lower.starts_with("<table")
        || head_lower.contains("<table"))
        && head_lower.contains('<')
        && let Some(wb) = parse_html_table(trimmed)
    {
        return Some(wb);
    }
    if matches!(ext.as_str(), "csv" | "tsv" | "xls" | "txt") || !text.contains('\0') {
        let forced = (ext == "tsv").then_some('\t');
        return parse_delimited(trimmed, forced);
    }
    None
}

fn is_utf8_or_utf16(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(&bytes[3..]).is_ok();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    std::str::from_utf8(bytes).is_ok()
}

fn decode_text(bytes: &[u8], legacy_decode: &impl Fn(&[u8]) -> Option<String>) -> Option<String> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        && let Ok(s) = std::str::from_utf8(&bytes[3..])
    {
        return Some(s.to_string());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some(s.to_string());
    }
    if let Some(s) = legacy_decode(bytes) {
        return Some(s);
    }
    if bytes.iter().take(4096).filter(|&&b| b == 0).count() > 8 {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

struct ZipReader<'a> {
    archive: crate::zip_io::ZipArchive<std::io::Cursor<&'a [u8]>>,
}

fn u16_le(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn u32_le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn u64_le(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

impl<'a> ZipReader<'a> {
    fn open(data: &'a [u8]) -> Option<Self> {
        let archive = crate::zip_io::ZipArchive::open(std::io::Cursor::new(data), data.len() as u64).ok()?;
        Some(Self { archive })
    }

    fn norm_name(raw: &str) -> String {
        raw.replace('\\', "/").trim_start_matches('/').to_string()
    }

    fn find_entry(&self, path: &str) -> Option<crate::zip_io::ZipEntry> {
        let want = path.trim_start_matches('/');
        self.archive
            .entries
            .iter()
            .find(|e| !e.is_dir && !e.is_symlink && Self::norm_name(&e.name).eq_ignore_ascii_case(want))
            .cloned()
    }

    fn contains(&self, path: &str) -> bool {
        self.find_entry(path).is_some()
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let entry = self.find_entry(path)?;
        self.archive.read_entry_bytes_allow_zero_crc(&entry, MAX_ZIP_ENTRY as u64).ok()
    }

    fn file_names(&self) -> Vec<String> {
        self.archive
            .entries
            .iter()
            .filter(|e| !e.is_dir && !e.is_symlink)
            .map(|e| Self::norm_name(&e.name))
            .collect()
    }
}

fn local_name(raw: &[u8]) -> &[u8] {
    match raw.iter().rposition(|&b| b == b':') {
        Some(i) => &raw[i + 1..],
        None => raw,
    }
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, want: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if local_name(a.key.as_ref()) == want {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

fn parse_ooxml(zip: &mut ZipReader<'_>) -> Option<Workbook> {
    let shared_strings = zip
        .read("xl/sharedStrings.xml")
        .map(|b| parse_shared_strings(&b))
        .unwrap_or_default();
    let date_styles = zip
        .read("xl/styles.xml")
        .map(|b| parse_ooxml_date_styles(&b))
        .unwrap_or_default();

    let (date_1904, mut sheet_defs) = zip
        .read("xl/workbook.xml")
        .map(|b| parse_ooxml_workbook(&b))
        .unwrap_or((false, vec![]));

    let rels = zip
        .read("xl/_rels/workbook.xml.rels")
        .map(|b| parse_ooxml_rels(&b))
        .unwrap_or_default();

    let mut targets: Vec<(String, String)> = Vec::new();
    for (name, rid) in sheet_defs.drain(..) {
        if let Some(target) = rels.get(&rid) {
            let path = resolve_xl_target(target);
            targets.push((name, path));
        }
    }
    if targets.is_empty() {
        let mut fallback: Vec<(usize, String)> = zip
            .file_names()
            .into_iter()
            .filter_map(|name| {
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("xl/worksheets/sheet") && lower.ends_with(".xml") {
                    let num = lower
                        .strip_prefix("xl/worksheets/sheet")?
                        .strip_suffix(".xml")?
                        .parse::<usize>()
                        .unwrap_or(usize::MAX);
                    Some((num, name))
                } else {
                    None
                }
            })
            .collect();
        fallback.sort_by_key(|(n, p)| (*n, p.clone()));
        for (idx, path) in fallback.into_iter().take(MAX_SHEETS) {
            let name = if idx == usize::MAX { format!("Sheet{}", targets.len() + 1) } else { format!("Sheet{idx}") };
            targets.push((name, path));
        }
    }
    if targets.is_empty() {
        return None;
    }

    let mut sheets = Vec::new();
    for (name, path) in targets.into_iter().take(MAX_SHEETS) {
        if let Some(xml) = zip.read(&path) {
            let sheet = parse_ooxml_sheet(&name, &xml, &shared_strings, &date_styles, date_1904);
            sheets.push(sheet);
        }
    }
    (!sheets.is_empty()).then_some(Workbook { sheets })
}

fn resolve_xl_target(target: &str) -> String {
    let t = target.replace('\\', "/");
    let t = t.trim_start_matches('/');
    if t.to_ascii_lowercase().starts_with("xl/") {
        return t.to_string();
    }
    let mut parts: Vec<&str> = vec!["xl"];
    for seg in t.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn parse_shared_strings(xml: &[u8]) -> Vec<String> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut out = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut in_rph = false;
    let mut cur = String::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                b"si" => {
                    in_si = true;
                    cur.clear();
                }
                b"rPh" => in_rph = true,
                b"t" if in_si && !in_rph => in_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                b"si" => {
                    out.push(std::mem::take(&mut cur));
                    in_si = false;
                    in_t = false;
                    in_rph = false;
                }
                b"rPh" => in_rph = false,
                b"t" => in_t = false,
                _ => {}
            },
            Ok(Event::Text(t)) if in_t => {
                if let Ok(s) = t.unescape() {
                    cur.push_str(&s);
                }
            }
            Ok(Event::CData(t)) if in_t => {
                cur.push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn is_date_num_fmt_id(id: u32, custom: &HashMap<u32, String>) -> bool {
    if matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58) {
        return true;
    }
    custom.get(&id).is_some_and(|fmt| looks_like_date_format(fmt))
}

fn looks_like_date_format(fmt: &str) -> bool {
    let mut in_quote = false;
    let mut in_bracket = false;
    let mut escaped = false;
    let mut cleaned = String::new();
    for c in fmt.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == '"' {
            in_quote = !in_quote;
            continue;
        }
        if in_quote {
            continue;
        }
        if c == '[' {
            in_bracket = true;
            continue;
        }
        if c == ']' {
            in_bracket = false;
            continue;
        }
        if !in_bracket {
            cleaned.push(c.to_ascii_lowercase());
        }
    }
    cleaned.contains("yy") || cleaned.contains("mm") || cleaned.contains("dd") || cleaned.contains("hh")
}

fn parse_ooxml_date_styles(xml: &[u8]) -> Vec<bool> {
    let mut reader = Reader::from_reader(xml);
    let mut custom = HashMap::new();
    let mut xfs = Vec::new();
    let mut in_cell_xfs = false;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                b"cellXfs" => in_cell_xfs = true,
                b"numFmt" => {
                    if let (Some(id), Some(code)) = (attr_str(&e, b"numFmtId").and_then(|s| s.parse().ok()), attr_str(&e, b"formatCode")) {
                        custom.insert(id, code);
                    }
                }
                b"xf" if in_cell_xfs => {
                    let id = attr_str(&e, b"numFmtId").and_then(|s| s.parse().ok()).unwrap_or(0);
                    xfs.push(id);
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                b"numFmt" => {
                    if let (Some(id), Some(code)) = (attr_str(&e, b"numFmtId").and_then(|s| s.parse().ok()), attr_str(&e, b"formatCode")) {
                        custom.insert(id, code);
                    }
                }
                b"xf" if in_cell_xfs => {
                    let id = attr_str(&e, b"numFmtId").and_then(|s| s.parse().ok()).unwrap_or(0);
                    xfs.push(id);
                }
                _ => {}
            },
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == b"cellXfs" => in_cell_xfs = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    xfs.into_iter().map(|id| is_date_num_fmt_id(id, &custom)).collect()
}

fn parse_ooxml_workbook(xml: &[u8]) -> (bool, Vec<(String, String)>) {
    let mut reader = Reader::from_reader(xml);
    let mut date_1904 = false;
    let mut sheets = Vec::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e)) => match local_name(e.name().as_ref()) {
                b"workbookPr" => {
                    if attr_str(&e, b"date1904").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
                        date_1904 = true;
                    }
                }
                b"sheet" => {
                    if let (Some(name), Some(rid)) = (attr_str(&e, b"name"), attr_str(&e, b"id")) {
                        sheets.push((name, rid));
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    (date_1904, sheets)
}

fn parse_ooxml_rels(xml: &[u8]) -> HashMap<String, String> {
    let mut reader = Reader::from_reader(xml);
    let mut rels = HashMap::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e)) if local_name(e.name().as_ref()) == b"Relationship" => {
                if let (Some(id), Some(target)) = (attr_str(&e, b"Id"), attr_str(&e, b"Target")) {
                    rels.insert(id, target);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    rels
}

fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let bytes = r.as_bytes();
    let mut col: usize = 0;
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        let v = (bytes[i].to_ascii_uppercase() - b'A') as usize + 1;
        col = col.checked_mul(26)?.checked_add(v)?;
        i += 1;
    }
    if i == 0 || i >= bytes.len() {
        return None;
    }
    let row: usize = r[i..].parse().ok()?;
    if row == 0 || col == 0 {
        return None;
    }
    Some((row - 1, col - 1))
}

fn parse_merge_ref(r: &str) -> Option<(usize, usize, usize, usize)> {
    let (a, b) = r.split_once(':')?;
    let (r1, c1) = parse_cell_ref(a.trim())?;
    let (r2, c2) = parse_cell_ref(b.trim())?;
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

fn format_excel_number(v: f64, is_date: bool, date_1904: bool) -> (String, bool) {
    if !v.is_finite() {
        return (String::new(), false);
    }
    if is_date && (0.0..=2_958_465.0).contains(&v) {
        return (format_excel_serial_date(v, date_1904), false);
    }
    if v.fract().abs() < 1e-11 && v.abs() < 1e15 {
        return (format!("{}", v.round() as i64), true);
    }
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    (s, true)
}

fn format_excel_serial_date(serial: f64, date_1904: bool) -> String {
    let days = serial.floor() as i64;
    let frac = serial - serial.floor();
    let secs = (frac * 86_400.0).round() as u32;
    if days == 0 && secs > 0 {
        let h = (secs / 3600) % 24;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        return if s == 0 { format!("{h:02}:{m:02}") } else { format!("{h:02}:{m:02}:{s:02}") };
    }

    let unix_days = if date_1904 {
        days - 24_107
    } else {
        let adj = if days > 60 { days - 1 } else { days };
        adj - 25_568
    };
    let (y, m, d, _, _) = crate::table::field::date_parts(unix_days * 86_400_000);
    if secs == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        let h = (secs / 3600) % 24;
        let min = (secs % 3600) / 60;
        let s = secs % 60;
        if s == 0 {
            format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}")
        } else {
            format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellType {
    Num,
    Shared,
    Inline,
    Bool,
}

fn rfind_sheet_data_end(tail: &[u8]) -> Option<usize> {
    let mut end = tail.len();
    while let Some(gt) = tail[..end].iter().rposition(|&b| b == b'>') {
        let mut p = gt;
        while p > 0 && tail[p - 1].is_ascii_whitespace() {
            p -= 1;
        }
        if p >= 11 && &tail[p - 9..p] == b"sheetData" {
            let mut s = p - 9;
            if s >= 2 && &tail[s - 2..s] == b"</" {
                return Some(gt + 1);
            }
            if s >= 1 && tail[s - 1] == b':' {
                s -= 1;
                while s > 0 && !matches!(tail[s - 1], b'<' | b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n') {
                    s -= 1;
                }
                if s >= 2 && &tail[s - 2..s] == b"</" {
                    return Some(gt + 1);
                }
            }
        }
        end = gt;
    }
    None
}

fn attr_usize(e: &quick_xml::events::BytesStart<'_>, want: &[u8]) -> Option<usize> {
    for a in e.attributes().flatten() {
        if local_name(a.key.as_ref()) == want {
            return std::str::from_utf8(a.value.as_ref()).ok()?.parse().ok();
        }
    }
    None
}

fn skip_past_sheet_data<'a>(
    xml: &'a [u8],
    pos: usize,
    truncated_rows: &mut bool,
    skipped: &mut bool,
) -> Option<Option<Reader<&'a [u8]>>> {
    if *skipped {
        return None;
    }
    let pos = pos.min(xml.len());
    let rel_end = rfind_sheet_data_end(&xml[pos..])?;
    let next_off = pos + rel_end;
    if !*truncated_rows && xml[pos..next_off].windows(2).any(|w| w == b"<c" || w == b":c") {
        *truncated_rows = true;
    }
    *skipped = true;
    if xml[next_off..].windows(10).any(|w| w == b"mergeCells") {
        let mut next = Reader::from_reader(&xml[next_off..]);
        next.config_mut().trim_text(false);
        next.config_mut().check_end_names = false;
        Some(Some(next))
    } else {
        Some(None)
    }
}

fn parse_ooxml_sheet(
    name: &str,
    xml: &[u8],
    shared_strings: &[String],
    date_styles: &[bool],
    date_1904: bool,
) -> Sheet {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut max_c = 0usize;
    let mut any = false;
    let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut skipped_sheet_data = false;
    let mut cur_row: usize = 0;
    let mut next_col: usize = 0;
    let mut in_cell = false;
    let mut cell_rc = (0usize, 0usize);
    let mut cell_type = CellType::Num;
    let mut cell_style: usize = 0;
    let mut in_v = false;
    let mut in_is = false;
    let mut in_t = false;
    let mut val_buf = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                b"row" => {
                    if let Some(r) = attr_usize(&e, b"r").filter(|&r| r > 0) {
                        cur_row = r - 1;
                    }
                    next_col = 0;
                    if cur_row >= MAX_ROWS + 32
                        && let Some(next) = skip_past_sheet_data(xml, reader.buffer_position() as usize, &mut truncated_rows, &mut skipped_sheet_data)
                    {
                        match next {
                            Some(r) => {
                                reader = r;
                                (in_cell, in_v, in_is, in_t) = (false, false, false, false);
                                buf.clear();
                                continue;
                            }
                            None => break,
                        }
                    }
                }
                b"c" => {
                    let mut rc: Option<(usize, usize)> = None;
                    let mut ty = CellType::Num;
                    let mut style = 0usize;
                    for a in e.attributes().flatten() {
                        match local_name(a.key.as_ref()) {
                            b"r" => rc = std::str::from_utf8(a.value.as_ref()).ok().and_then(parse_cell_ref),
                            b"t" => {
                                ty = match a.value.as_ref() {
                                    b"s" => CellType::Shared,
                                    b"inlineStr" | b"str" | b"e" => CellType::Inline,
                                    b"b" => CellType::Bool,
                                    _ => CellType::Num,
                                };
                            }
                            b"s" => style = std::str::from_utf8(a.value.as_ref()).ok().and_then(|s| s.parse().ok()).unwrap_or(0),
                            _ => {}
                        }
                    }
                    let (r, c) = rc.unwrap_or((cur_row, next_col));
                    next_col = c + 1;
                    if r >= MAX_ROWS {
                        truncated_rows = true;
                        in_cell = false;
                        if let Some(next) = skip_past_sheet_data(xml, reader.buffer_position() as usize, &mut truncated_rows, &mut skipped_sheet_data) {
                            match next {
                                Some(r) => {
                                    reader = r;
                                    (in_v, in_is, in_t) = (false, false, false);
                                    buf.clear();
                                    continue;
                                }
                                None => break,
                            }
                        }
                    } else if c >= MAX_COLS {
                        truncated_cols = true;
                        in_cell = false;
                    } else {
                        in_cell = true;
                        cell_rc = (r, c);
                        cell_type = ty;
                        cell_style = style;
                        val_buf.clear();
                    }
                }
                b"v" if in_cell => {
                    in_v = true;
                    val_buf.clear();
                }
                b"is" if in_cell => {
                    in_is = true;
                    val_buf.clear();
                }
                b"t" if in_cell && in_is => in_t = true,
                b"mergeCell" => {
                    if let Some(m) = attr_str(&e, b"ref").and_then(|s| parse_merge_ref(&s)) {
                        merges.push(m);
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                b"row" => {
                    if let Some(r) = attr_usize(&e, b"r").filter(|&r| r > 0) {
                        cur_row = r;
                    } else {
                        cur_row += 1;
                    }
                    if cur_row >= MAX_ROWS + 32
                        && let Some(next) = skip_past_sheet_data(xml, reader.buffer_position() as usize, &mut truncated_rows, &mut skipped_sheet_data)
                    {
                        match next {
                            Some(r) => {
                                reader = r;
                                (in_cell, in_v, in_is, in_t) = (false, false, false, false);
                                buf.clear();
                                continue;
                            }
                            None => break,
                        }
                    }
                }
                b"c" => {
                    let (_, c) = attr_str(&e, b"r")
                        .and_then(|s| parse_cell_ref(&s))
                        .unwrap_or((cur_row, next_col));
                    next_col = c + 1;
                }
                b"mergeCell" => {
                    if let Some(m) = attr_str(&e, b"ref").and_then(|s| parse_merge_ref(&s)) {
                        merges.push(m);
                    }
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                b"row" => cur_row += 1,
                b"v" => in_v = false,
                b"is" => {
                    in_is = false;
                    in_t = false;
                }
                b"t" => in_t = false,
                b"c" => {
                    if in_cell {
                        let (text, numeric) = match cell_type {
                            CellType::Shared => {
                                let idx = val_buf.trim().parse::<usize>().ok();
                                let s = idx.and_then(|i| shared_strings.get(i)).cloned().unwrap_or_default();
                                (s, false)
                            }
                            CellType::Inline => (std::mem::take(&mut val_buf), false),
                            CellType::Bool => (if val_buf.trim() == "1" { "TRUE" } else { "FALSE" }.to_string(), false),
                            CellType::Num => {
                                let trimmed = val_buf.trim();
                                if let Ok(v) = trimmed.parse::<f64>() {
                                    let is_date = date_styles.get(cell_style).copied().unwrap_or(false);
                                    format_excel_number(v, is_date, date_1904)
                                } else {
                                    (trimmed.to_string(), false)
                                }
                            }
                        };
                        if !text.is_empty() {
                            let (r, c) = cell_rc;
                            if rows.len() <= r {
                                rows.resize_with(r + 1, Vec::new);
                            }
                            if rows[r].len() <= c {
                                rows[r].resize_with(c + 1, Cell::empty);
                            }
                            rows[r][c] = Cell::value(text, numeric);
                            max_c = max_c.max(c + 1);
                            any = true;
                        }
                    }
                    in_cell = false;
                    in_v = false;
                    in_is = false;
                    in_t = false;
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_v || in_t => {
                if let Ok(s) = t.unescape() {
                    val_buf.push_str(&s);
                }
            }
            Ok(Event::CData(t)) if in_v || in_t => {
                val_buf.push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    finalize_sheet(name, rows, max_c, any, &merges, truncated_rows, truncated_cols)
}

fn finalize_sheet(
    name: &str,
    mut rows: Vec<Vec<Cell>>,
    mut max_c: usize,
    any: bool,
    merges: &[(usize, usize, usize, usize)],
    truncated_rows: bool,
    truncated_cols: bool,
) -> Sheet {
    let mut max_r = rows.len().min(MAX_ROWS);
    for &(r1, c1, r2, c2) in merges {
        if r1 < MAX_ROWS
            && c1 < MAX_COLS
            && rows.get(r1).and_then(|row| row.get(c1)).is_some_and(|cell| !cell.text.is_empty())
        {
            max_r = max_r.max((r2 + 1).min(MAX_ROWS));
            max_c = max_c.max((c2 + 1).min(MAX_COLS));
        }
    }
    if !any {
        return Sheet { name: name.to_string(), rows: vec![], ncols: 0, truncated_rows, truncated_cols };
    }

    rows.resize_with(max_r, Vec::new);
    for row in &mut rows {
        row.resize_with(max_c, Cell::empty);
    }
    for &(r1, c1, r2, c2) in merges {
        if r1 >= max_r || c1 >= max_c {
            continue;
        }
        let r2 = r2.min(max_r - 1);
        let c2 = c2.min(max_c - 1);
        if rows[r1][c1].covered {
            continue;
        }
        rows[r1][c1].rowspan = (r2 - r1 + 1) as u32;
        rows[r1][c1].colspan = (c2 - c1 + 1) as u32;
        for (r, row) in rows.iter_mut().enumerate().take(r2 + 1).skip(r1) {
            for (c, cell) in row.iter_mut().enumerate().take(c2 + 1).skip(c1) {
                if (r, c) != (r1, c1) {
                    cell.covered = true;
                }
            }
        }
    }

    Sheet { name: name.to_string(), rows, ncols: max_c, truncated_rows, truncated_cols }
}

fn build_sheet(
    name: &str,
    cells: HashMap<(usize, usize), Cell>,
    merges: &[(usize, usize, usize, usize)],
    truncated_rows: bool,
    truncated_cols: bool,
) -> Sheet {
    let mut max_r = 0usize;
    let mut max_c = 0usize;
    let mut any = false;
    for &(r, c) in cells.keys() {
        if r < MAX_ROWS && c < MAX_COLS {
            any = true;
            max_r = max_r.max(r + 1);
            max_c = max_c.max(c + 1);
        }
    }
    if !any {
        return Sheet { name: name.to_string(), rows: vec![], ncols: 0, truncated_rows, truncated_cols };
    }

    let mut rows = vec![vec![Cell::empty(); max_c]; max_r];
    for ((r, c), cell) in cells {
        if r < max_r && c < max_c {
            rows[r][c] = cell;
        }
    }
    finalize_sheet(name, rows, max_c, any, merges, truncated_rows, truncated_cols)
}

fn parse_ods(zip: &mut ZipReader<'_>) -> Option<Workbook> {
    let xml = zip.read("content.xml")?;
    let mut reader = Reader::from_reader(xml.as_slice());
    reader.config_mut().trim_text(false);
    let mut sheets = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cells: HashMap<(usize, usize), Cell> = HashMap::new();
    let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut row_idx = 0usize;
    let mut row_rep = 1usize;
    let mut col_idx = 0usize;
    let mut cell_rep = 1usize;
    let mut cell_span = (1usize, 1usize);
    let mut cell_numeric = false;
    let mut cell_text = String::new();
    let mut in_cell = false;
    let mut in_p = false;
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                b"table" if sheets.len() < MAX_SHEETS => {
                    cur_name = Some(attr_str(&e, b"name").unwrap_or_else(|| format!("Sheet{}", sheets.len() + 1)));
                    cells.clear();
                    merges.clear();
                    row_idx = 0;
                    truncated_rows = false;
                    truncated_cols = false;
                }
                b"table-row" if cur_name.is_some() => {
                    col_idx = 0;
                    row_rep = attr_str(&e, b"number-rows-repeated")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_ROWS);
                }
                b"table-cell" | b"covered-table-cell" if cur_name.is_some() => {
                    cell_rep = attr_str(&e, b"number-columns-repeated")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_COLS);
                    let cs = attr_str(&e, b"number-columns-spanned").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                    let rs = attr_str(&e, b"number-rows-spanned").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
                    cell_span = (rs, cs);
                    cell_numeric = attr_str(&e, b"value-type").is_some_and(|t| matches!(t.as_str(), "float" | "currency" | "percentage"));
                    cell_text.clear();
                    in_cell = local_name(e.name().as_ref()) == b"table-cell";
                }
                b"p" if in_cell => {
                    if !cell_text.is_empty() {
                        cell_text.push('\n');
                    }
                    in_p = true;
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                b"table-cell" | b"covered-table-cell" if cur_name.is_some() => {
                    let rep = attr_str(&e, b"number-columns-repeated")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_COLS);
                    col_idx = col_idx.saturating_add(rep);
                }
                b"table-row" if cur_name.is_some() => {
                    let rep = attr_str(&e, b"number-rows-repeated")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, MAX_ROWS);
                    row_idx = row_idx.saturating_add(rep);
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                b"p" => in_p = false,
                b"table-cell" | b"covered-table-cell" if cur_name.is_some() => {
                    if in_cell && !cell_text.trim().is_empty() {
                        for dr in 0..row_rep.min(MAX_ROWS.saturating_sub(row_idx)) {
                            let r = row_idx + dr;
                            for dc in 0..cell_rep.min(MAX_COLS.saturating_sub(col_idx)) {
                                let c = col_idx + dc;
                                cells.insert((r, c), Cell::value(cell_text.clone(), cell_numeric));
                                if cell_span.0 > 1 || cell_span.1 > 1 {
                                    merges.push((r, c, r + cell_span.0 - 1, c + cell_span.1 - 1));
                                }
                            }
                            if col_idx + cell_rep > MAX_COLS {
                                truncated_cols = true;
                            }
                        }
                        if row_idx + row_rep > MAX_ROWS {
                            truncated_rows = true;
                        }
                    }
                    col_idx = col_idx.saturating_add(cell_rep);
                    in_cell = false;
                    in_p = false;
                }
                b"table-row" if cur_name.is_some() => {
                    row_idx = row_idx.saturating_add(row_rep);
                }
                b"table" => {
                    if let Some(name) = cur_name.take() {
                        sheets.push(build_sheet(&name, std::mem::take(&mut cells), &merges, truncated_rows, truncated_cols));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_p => {
                if let Ok(s) = t.unescape() {
                    cell_text.push_str(&s);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    (!sheets.is_empty()).then_some(Workbook { sheets })
}

fn parse_spreadsheetml(xml: &str) -> Option<Workbook> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut sheets = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cells: HashMap<(usize, usize), Cell> = HashMap::new();
    let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut row_idx = 0usize;
    let mut col_idx = 0usize;
    let mut cur_cell = (0usize, 0usize);
    let mut cell_numeric = false;
    let mut in_data = false;
    let mut data_buf = String::new();
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                b"Worksheet" if sheets.len() < MAX_SHEETS => {
                    cur_name = Some(attr_str(&e, b"Name").unwrap_or_else(|| format!("Sheet{}", sheets.len() + 1)));
                    cells.clear();
                    merges.clear();
                    row_idx = 0;
                    truncated_rows = false;
                    truncated_cols = false;
                }
                b"Row" if cur_name.is_some() => {
                    if let Some(idx) = attr_str(&e, b"Index").and_then(|s| s.parse::<usize>().ok()).filter(|&i| i > 0) {
                        row_idx = idx - 1;
                    }
                    col_idx = 0;
                }
                b"Cell" if cur_name.is_some() => {
                    if let Some(idx) = attr_str(&e, b"Index").and_then(|s| s.parse::<usize>().ok()).filter(|&i| i > 0) {
                        col_idx = idx - 1;
                    }
                    cur_cell = (row_idx, col_idx);
                    let ma = attr_str(&e, b"MergeAcross").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    let md = attr_str(&e, b"MergeDown").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    if (ma > 0 || md > 0) && row_idx < MAX_ROWS && col_idx < MAX_COLS {
                        merges.push((row_idx, col_idx, row_idx + md, col_idx + ma));
                    }
                    col_idx += 1 + ma;
                }
                b"Data" if cur_name.is_some() => {
                    cell_numeric = attr_str(&e, b"Type").is_some_and(|t| t.eq_ignore_ascii_case("Number"));
                    in_data = true;
                    data_buf.clear();
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                b"Row" if cur_name.is_some() => {
                    if let Some(idx) = attr_str(&e, b"Index").and_then(|s| s.parse::<usize>().ok()).filter(|&i| i > 0) {
                        row_idx = idx;
                    } else {
                        row_idx += 1;
                    }
                }
                b"Cell" if cur_name.is_some() => {
                    if let Some(idx) = attr_str(&e, b"Index").and_then(|s| s.parse::<usize>().ok()).filter(|&i| i > 0) {
                        col_idx = idx;
                    } else {
                        col_idx += 1;
                    }
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                b"Data" if in_data => {
                    in_data = false;
                    let (r, c) = cur_cell;
                    if r >= MAX_ROWS {
                        truncated_rows = true;
                    } else if c >= MAX_COLS {
                        truncated_cols = true;
                    } else if !data_buf.is_empty() {
                        cells.insert((r, c), Cell::value(std::mem::take(&mut data_buf), cell_numeric));
                    }
                }
                b"Row" if cur_name.is_some() => row_idx += 1,
                b"Worksheet" => {
                    if let Some(name) = cur_name.take() {
                        sheets.push(build_sheet(&name, std::mem::take(&mut cells), &merges, truncated_rows, truncated_cols));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_data => {
                if let Ok(s) = t.unescape() {
                    data_buf.push_str(&s);
                }
            }
            Ok(Event::CData(t)) if in_data => {
                data_buf.push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    (!sheets.is_empty()).then_some(Workbook { sheets })
}

fn html_tag(n: &Handle) -> Option<String> {
    match &n.data {
        NodeData::Element { name, .. } => Some(name.local.to_string().to_ascii_lowercase()),
        _ => None,
    }
}

fn html_attr(n: &Handle, key: &str) -> Option<String> {
    match &n.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| str::eq_ignore_ascii_case(&a.name.local, key))
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn html_cell_text(n: &Handle, out: &mut String) {
    match &n.data {
        NodeData::Text { contents } => out.push_str(&contents.borrow().replace('\u{a0}', " ")),
        NodeData::Element { .. } => {
            let t = html_tag(n).unwrap_or_default();
            if matches!(t.as_str(), "style" | "script" | "head" | "meta" | "link" | "title") {
                return;
            }
            if t == "br" {
                out.push('\n');
                return;
            }
            let block = matches!(t.as_str(), "p" | "div" | "li");
            if block && !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            for c in n.children.borrow().iter() {
                html_cell_text(c, out);
            }
        }
        _ => {
            for c in n.children.borrow().iter() {
                html_cell_text(c, out);
            }
        }
    }
}

fn collect_html_tables(n: &Handle, out: &mut Vec<Handle>) {
    if html_tag(n).as_deref() == Some("table") {
        out.push(n.clone());
        return;
    }
    for c in n.children.borrow().iter() {
        collect_html_tables(c, out);
    }
}

fn parse_html_table(html: &str) -> Option<Workbook> {
    let dom = html5ever::parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes())
        .ok()?;
    let mut tables = Vec::new();
    collect_html_tables(&dom.document, &mut tables);
    if tables.is_empty() {
        return None;
    }
    let mut sheets = Vec::new();
    for (idx, tbl) in tables.into_iter().take(MAX_SHEETS).enumerate() {
        let mut trs = Vec::new();
        fn walk_rows(n: &Handle, out: &mut Vec<Handle>) {
            for c in n.children.borrow().iter() {
                match html_tag(c).as_deref() {
                    Some("thead" | "tbody" | "tfoot") => walk_rows(c, out),
                    Some("tr") => out.push(c.clone()),
                    _ => {}
                }
            }
        }
        walk_rows(&tbl, &mut trs);
        let mut cells: HashMap<(usize, usize), Cell> = HashMap::new();
        let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut taken: Vec<Vec<bool>> = Vec::new();
        let truncated_rows = trs.len() > MAX_ROWS;
        let mut truncated_cols = false;
        for (r, tr) in trs.into_iter().take(MAX_ROWS).enumerate() {
            if taken.len() <= r {
                taken.resize_with(r + 1, Vec::new);
            }
            let mut c = 0usize;
            for td in tr.children.borrow().iter() {
                if !matches!(html_tag(td).as_deref(), Some("td" | "th")) {
                    continue;
                }
                while taken[r].get(c).copied().unwrap_or(false) {
                    c += 1;
                }
                let colspan = html_attr(td, "colspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, MAX_COLS);
                let rowspan = html_attr(td, "rowspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, MAX_ROWS);
                if c >= MAX_COLS {
                    truncated_cols = true;
                    break;
                }
                let cs = colspan.min(MAX_COLS - c);
                let rs = rowspan.min(MAX_ROWS - r);
                for rr in r..r + rs {
                    if taken.len() <= rr {
                        taken.resize_with(rr + 1, Vec::new);
                    }
                    if taken[rr].len() < c + cs {
                        taken[rr].resize(c + cs, false);
                    }
                    for cc in c..c + cs {
                        taken[rr][cc] = true;
                    }
                }
                let mut raw = String::new();
                html_cell_text(td, &mut raw);
                let text = raw
                    .lines()
                    .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let numeric = !text.is_empty() && text.replace(',', "").parse::<f64>().is_ok();
                if !text.is_empty() {
                    cells.insert((r, c), Cell::value(text, numeric));
                }
                if rs > 1 || cs > 1 {
                    merges.push((r, c, r + rs - 1, c + cs - 1));
                }
                c += cs;
            }
        }
        let sheet = build_sheet(&format!("Sheet{}", idx + 1), cells, &merges, truncated_rows, truncated_cols);
        if !sheet.rows.is_empty() {
            sheets.push(sheet);
        }
    }
    (!sheets.is_empty()).then_some(Workbook { sheets })
}

fn detect_delimiter(text: &str) -> char {
    let sample: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(10).collect();
    if sample.is_empty() {
        return ',';
    }
    let score = |delim: char| -> usize {
        let mut counts = Vec::new();
        for line in &sample {
            let mut in_q = false;
            let mut n = 0usize;
            for ch in line.chars() {
                if ch == '"' {
                    in_q = !in_q;
                } else if ch == delim && !in_q {
                    n += 1;
                }
            }
            counts.push(n);
        }
        let non_zero = counts.iter().filter(|&&c| c > 0).count();
        if non_zero == 0 {
            return 0;
        }
        let sum: usize = counts.iter().sum();
        non_zero * 100 + sum
    };
    let (sc, st, ss) = (score(','), score('\t'), score(';'));
    if st > sc && st >= ss {
        '\t'
    } else if ss > sc && ss > st {
        ';'
    } else {
        ','
    }
}

fn parse_delimited(text: &str, forced_delim: Option<char>) -> Option<Workbook> {
    let delim = forced_delim.unwrap_or_else(|| detect_delimiter(text));
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut cur_row: Vec<Cell> = Vec::new();
    let mut field = String::new();
    let mut in_quote = false;
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut chars = text.chars().peekable();

    let push_field = |cur_row: &mut Vec<Cell>, field: &mut String, truncated_cols: &mut bool| {
        let s = std::mem::take(field);
        if cur_row.len() < MAX_COLS {
            let trimmed = s.trim();
            let numeric = !trimmed.is_empty() && trimmed.replace(',', "").parse::<f64>().is_ok();
            cur_row.push(Cell::value(s, numeric));
        } else {
            *truncated_cols = true;
        }
    };

    while let Some(ch) = chars.next() {
        if in_quote {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quote = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => in_quote = true,
            c if c == delim => push_field(&mut cur_row, &mut field, &mut truncated_cols),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                push_field(&mut cur_row, &mut field, &mut truncated_cols);
                if rows.len() < MAX_ROWS {
                    rows.push(std::mem::take(&mut cur_row));
                } else {
                    truncated_rows = true;
                    break;
                }
            }
            '\n' => {
                push_field(&mut cur_row, &mut field, &mut truncated_cols);
                if rows.len() < MAX_ROWS {
                    rows.push(std::mem::take(&mut cur_row));
                } else {
                    truncated_rows = true;
                    break;
                }
            }
            c => field.push(c),
        }
    }
    if !truncated_rows && (!field.is_empty() || !cur_row.is_empty()) {
        push_field(&mut cur_row, &mut field, &mut truncated_cols);
        rows.push(cur_row);
    }
    while rows.last().is_some_and(|r| r.iter().all(|c| c.text.trim().is_empty())) {
        rows.pop();
    }
    if rows.is_empty() {
        return None;
    }
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    for r in &mut rows {
        r.resize_with(ncols, Cell::empty);
    }
    Some(Workbook {
        sheets: vec![Sheet { name: "Sheet1".into(), rows, ncols, truncated_rows, truncated_cols }],
    })
}

fn extract_cfb_stream(data: &[u8], names: &[&str]) -> Option<Vec<u8>> {
    if data.len() < 512 || !data.starts_with(OLE2_MAGIC) {
        return None;
    }
    let sector_shift = u16_le(data, 30)? as u32;
    let sector_size = 1usize.checked_shl(sector_shift)?;
    if !matches!(sector_size, 512 | 4096) {
        return None;
    }
    let mini_shift = u16_le(data, 32)? as u32;
    let mini_size = 1usize.checked_shl(mini_shift).filter(|&s| s >= 16 && s <= sector_size)?;
    let first_dir = u32_le(data, 48)?;
    let mini_cutoff = u32_le(data, 56)? as usize;
    let first_mini_fat = u32_le(data, 60)?;
    let first_difat = u32_le(data, 68)?;
    let num_difat = u32_le(data, 72)? as usize;

    let sector_slice = |sec: u32| -> Option<&[u8]> {
        let off = (sec as usize).checked_add(1)?.checked_mul(sector_size)?;
        data.get(off..off + sector_size)
    };

    let mut fat_sectors = Vec::new();
    for i in 0..109 {
        let s = u32_le(data, 76 + i * 4)?;
        if s < 0xFFFF_FFFC {
            fat_sectors.push(s);
        }
    }
    let mut difat_sec = first_difat;
    for _ in 0..num_difat.min(1024) {
        if difat_sec >= 0xFFFF_FFFC {
            break;
        }
        let Some(sec) = sector_slice(difat_sec) else { break };
        let entries = sector_size / 4 - 1;
        for i in 0..entries {
            let s = u32_le(sec, i * 4).unwrap_or(0xFFFF_FFFF);
            if s < 0xFFFF_FFFC {
                fat_sectors.push(s);
            }
        }
        difat_sec = u32_le(sec, entries * 4).unwrap_or(0xFFFF_FFFE);
    }

    let mut fat = Vec::with_capacity(fat_sectors.len() * (sector_size / 4));
    for s in fat_sectors {
        let Some(sec) = sector_slice(s) else { break };
        for &chunk in sec.as_chunks::<4>().0 {
            fat.push(u32::from_le_bytes(chunk));
        }
    }

    let read_chain = |start: u32, max_len: usize| -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut cur = start;
        let mut steps = 0usize;
        while cur < 0xFFFF_FFFC && steps < 65_536 && out.len() < max_len {
            let sec = sector_slice(cur)?;
            out.extend_from_slice(sec);
            cur = *fat.get(cur as usize)?;
            steps += 1;
        }
        out.truncate(max_len);
        Some(out)
    };

    let dir_bytes = read_chain(first_dir, 4 << 20)?;
    let mut root_mini_stream: Option<Vec<u8>> = None;
    let mut mini_fat: Option<Vec<u32>> = None;
    let mut found: Option<(u32, usize)> = None;

    for (idx, entry) in dir_bytes.as_chunks::<128>().0.iter().enumerate() {
        let obj_type = entry[66];
        let name_len = (u16_le(entry, 64).unwrap_or(0) as usize).min(64);
        let u16s: Vec<u16> = entry[..name_len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .take_while(|&v| v != 0)
            .collect();
        let name = String::from_utf16_lossy(&u16s);
        let start = u32_le(entry, 116).unwrap_or(0xFFFF_FFFE);
        let size = if sector_size == 4096 {
            usize::try_from(u64_le(entry, 120).unwrap_or(0)).unwrap_or(0)
        } else {
            u32_le(entry, 120).unwrap_or(0) as usize
        };
        if idx == 0 && obj_type == 5 && start < 0xFFFF_FFFC && size > 0 {
            root_mini_stream = read_chain(start, size.min(MAX_ZIP_ENTRY));
        } else if obj_type == 2 && names.iter().any(|w| name.eq_ignore_ascii_case(w)) {
            found = Some((start, size.min(MAX_ZIP_ENTRY)));
            break;
        }
    }

    let (start, size) = found?;
    if size < mini_cutoff {
        let mini_stream = root_mini_stream?;
        let mf = mini_fat.get_or_insert_with(|| {
            read_chain(first_mini_fat, 1 << 20)
                .map(|b| b.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c)).collect())
                .unwrap_or_default()
        });
        let mut out = Vec::with_capacity(size);
        let mut cur = start;
        let mut steps = 0usize;
        while cur < 0xFFFF_FFFC && steps < 65_536 && out.len() < size {
            let off = (cur as usize).checked_mul(mini_size)?;
            let slice = mini_stream.get(off..off + mini_size)?;
            out.extend_from_slice(slice);
            cur = *mf.get(cur as usize)?;
            steps += 1;
        }
        out.truncate(size);
        Some(out)
    } else {
        read_chain(start, size)
    }
}

fn read_biff_unicode_str(data: &[u8], off: usize, len_is_byte: bool) -> Option<(String, usize)> {
    let (nchars, mut pos) = if len_is_byte {
        (*data.get(off)? as usize, off + 1)
    } else {
        (u16_le(data, off)? as usize, off + 2)
    };
    let flags = *data.get(pos)?;
    pos += 1;
    let is_utf16 = (flags & 0x01) != 0;
    let has_ext = (flags & 0x04) != 0;
    let has_rich = (flags & 0x08) != 0;
    let rich_runs = if has_rich {
        let v = u16_le(data, pos)? as usize;
        pos += 2;
        v
    } else {
        0
    };
    let ext_len = if has_ext {
        let v = u32_le(data, pos)? as usize;
        pos += 4;
        v
    } else {
        0
    };
    let s = if is_utf16 {
        let end = pos.checked_add(nchars.checked_mul(2)?)?;
        let u16s: Vec<u16> = data
            .get(pos..end)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        pos = end;
        String::from_utf16_lossy(&u16s)
    } else {
        let end = pos.checked_add(nchars)?;
        let bytes = data.get(pos..end)?;
        pos = end;
        bytes.iter().map(|&b| b as char).collect()
    };
    pos = pos.saturating_add(rich_runs * 4).saturating_add(ext_len);
    Some((s, pos))
}

fn decode_rk(rk: u32) -> f64 {
    let mut val = if (rk & 0x02) != 0 {
        ((rk as i32) >> 2) as f64
    } else {
        f64::from_bits(((rk & 0xFFFF_FFFC) as u64) << 32)
    };
    if (rk & 0x01) != 0 {
        val /= 100.0;
    }
    val
}

fn parse_biff8_sst(chunks: &[&[u8]]) -> Vec<String> {
    let Some(first) = chunks.first() else { return vec![] };
    let Some(unique) = u32_le(first, 4).map(|v| (v as usize).min(200_000)) else { return vec![] };
    let mut ci = 0usize;
    let mut pos = 8usize;
    let mut out = Vec::with_capacity(unique.min(4096));

    let read_u8 = |ci: &mut usize, pos: &mut usize| -> Option<u8> {
        while *ci < chunks.len() && *pos >= chunks[*ci].len() {
            *ci += 1;
            *pos = 0;
        }
        let b = *chunks.get(*ci)?.get(*pos)?;
        *pos += 1;
        Some(b)
    };
    let read_u16 = |ci: &mut usize, pos: &mut usize| -> Option<u16> {
        let lo = read_u8(ci, pos)?;
        let hi = read_u8(ci, pos)?;
        Some(u16::from_le_bytes([lo, hi]))
    };
    let read_u32 = |ci: &mut usize, pos: &mut usize| -> Option<u32> {
        let a = read_u8(ci, pos)?;
        let b = read_u8(ci, pos)?;
        let c = read_u8(ci, pos)?;
        let d = read_u8(ci, pos)?;
        Some(u32::from_le_bytes([a, b, c, d]))
    };
    let skip_bytes = |ci: &mut usize, pos: &mut usize, mut n: usize| {
        while n > 0 && *ci < chunks.len() {
            let rem = chunks[*ci].len().saturating_sub(*pos);
            if rem == 0 {
                *ci += 1;
                *pos = 0;
                continue;
            }
            let take = n.min(rem);
            *pos += take;
            n -= take;
        }
    };

    for _ in 0..unique {
        let Some(nchars) = read_u16(&mut ci, &mut pos).map(|v| v as usize) else { break };
        let Some(flags) = read_u8(&mut ci, &mut pos) else { break };
        let mut is_utf16 = (flags & 0x01) != 0;
        let rich_runs = if (flags & 0x08) != 0 { read_u16(&mut ci, &mut pos).unwrap_or(0) as usize } else { 0 };
        let ext_len = if (flags & 0x04) != 0 { read_u32(&mut ci, &mut pos).unwrap_or(0) as usize } else { 0 };

        let mut s = String::new();
        let mut left = nchars;
        while left > 0 && ci < chunks.len() {
            let rem = chunks[ci].len().saturating_sub(pos);
            if rem == 0 {
                ci += 1;
                pos = 0;
                if ci >= chunks.len() {
                    break;
                }
                if let Some(&f) = chunks[ci].first() {
                    is_utf16 = (f & 0x01) != 0;
                    pos = 1;
                }
                continue;
            }
            if is_utf16 {
                let avail_chars = (chunks[ci].len() - pos) / 2;
                let take = left.min(avail_chars);
                if take == 0 {
                    pos = chunks[ci].len();
                    continue;
                }
                let slice = &chunks[ci][pos..pos + take * 2];
                let u16s: Vec<u16> = slice.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
                s.push_str(&String::from_utf16_lossy(&u16s));
                pos += take * 2;
                left -= take;
            } else {
                let take = left.min(chunks[ci].len() - pos);
                let slice = &chunks[ci][pos..pos + take];
                for &b in slice {
                    s.push(b as char);
                }
                pos += take;
                left -= take;
            }
        }
        skip_bytes(&mut ci, &mut pos, rich_runs * 4 + ext_len);
        out.push(s);
    }
    out
}

fn parse_biff8(data: &[u8]) -> Option<Workbook> {
    let stream = extract_cfb_stream(data, &["Workbook", "Book"])?;
    let mut records: Vec<(usize, u16, &[u8])> = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= stream.len() {
        let rt = u16_le(&stream, pos)?;
        let len = u16_le(&stream, pos + 2)? as usize;
        let body = stream.get(pos + 4..pos + 4 + len)?;
        records.push((pos, rt, body));
        pos += 4 + len;
    }

    let mut date_1904 = false;
    let mut custom_fmts: HashMap<u32, String> = HashMap::new();
    let mut xf_fmts: Vec<u32> = Vec::new();
    let mut sst: Vec<String> = Vec::new();
    let mut boundsheets: Vec<(usize, String)> = Vec::new();

    let mut i = 0;
    while i < records.len() {
        let (_, rt, body) = records[i];
        match rt {
            0x0022 => {
                if u16_le(body, 0) == Some(1) {
                    date_1904 = true;
                }
            }
            0x041E => {
                if let (Some(id), Some((fmt, _))) = (u16_le(body, 0), read_biff_unicode_str(body, 2, false)) {
                    custom_fmts.insert(id as u32, fmt);
                }
            }
            0x00E0 => {
                if let Some(fmt_id) = u16_le(body, 2) {
                    xf_fmts.push(fmt_id as u32);
                }
            }
            0x0085 => {
                if let (Some(off), Some((name, _))) = (u32_le(body, 0), read_biff_unicode_str(body, 6, true)) {
                    let sheet_type = body.get(5).copied().unwrap_or(0);
                    if sheet_type == 0 {
                        boundsheets.push((off as usize, name));
                    }
                }
            }
            0x00FC => {
                let mut chunks = vec![body];
                while i + 1 < records.len() && records[i + 1].1 == 0x003C {
                    i += 1;
                    chunks.push(records[i].2);
                }
                sst = parse_biff8_sst(&chunks);
            }
            0x000A => break,
            _ => {}
        }
        i += 1;
    }

    if boundsheets.is_empty() {
        return None;
    }
    let date_styles: Vec<bool> = xf_fmts.iter().map(|&id| is_date_num_fmt_id(id, &custom_fmts)).collect();
    let mut sheets = Vec::new();

    for (start_off, name) in boundsheets.into_iter().take(MAX_SHEETS) {
        let Some(mut idx) = records.iter().position(|(off, _, _)| *off == start_off) else { continue };
        let mut cells: HashMap<(usize, usize), Cell> = HashMap::new();
        let mut merges: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut truncated_rows = false;
        let mut truncated_cols = false;
        let mut pending_formula_rc: Option<(usize, usize)> = None;

        while idx < records.len() {
            let (_, rt, body) = records[idx];
            if rt == 0x000A {
                break;
            }
            match rt {
                0x00FD => {

                    if let (Some(r), Some(c), Some(si)) = (u16_le(body, 0), u16_le(body, 2), u32_le(body, 6)) {
                        let (r, c) = (r as usize, c as usize);
                        if r >= MAX_ROWS {
                            truncated_rows = true;
                        } else if c >= MAX_COLS {
                            truncated_cols = true;
                        } else if let Some(s) = sst.get(si as usize).filter(|s| !s.is_empty()) {
                            cells.insert((r, c), Cell::value(s.clone(), false));
                        }
                    }
                }
                0x0204 | 0x00D6 => {

                    if let (Some(r), Some(c), Some((s, _))) = (u16_le(body, 0), u16_le(body, 2), read_biff_unicode_str(body, 6, false)) {
                        let (r, c) = (r as usize, c as usize);
                        if r >= MAX_ROWS {
                            truncated_rows = true;
                        } else if c >= MAX_COLS {
                            truncated_cols = true;
                        } else if !s.is_empty() {
                            cells.insert((r, c), Cell::value(s, false));
                        }
                    }
                }
                0x0203 => {

                    if let (Some(r), Some(c), Some(xf), Some(bits)) = (u16_le(body, 0), u16_le(body, 2), u16_le(body, 4), u64_le(body, 6)) {
                        let (r, c) = (r as usize, c as usize);
                        if r >= MAX_ROWS {
                            truncated_rows = true;
                        } else if c >= MAX_COLS {
                            truncated_cols = true;
                        } else {
                            let is_date = date_styles.get(xf as usize).copied().unwrap_or(false);
                            let (text, num) = format_excel_number(f64::from_bits(bits), is_date, date_1904);
                            if !text.is_empty() {
                                cells.insert((r, c), Cell::value(text, num));
                            }
                        }
                    }
                }
                0x027E => {

                    if let (Some(r), Some(c), Some(xf), Some(rk)) = (u16_le(body, 0), u16_le(body, 2), u16_le(body, 4), u32_le(body, 6)) {
                        let (r, c) = (r as usize, c as usize);
                        if r >= MAX_ROWS {
                            truncated_rows = true;
                        } else if c >= MAX_COLS {
                            truncated_cols = true;
                        } else {
                            let is_date = date_styles.get(xf as usize).copied().unwrap_or(false);
                            let (text, num) = format_excel_number(decode_rk(rk), is_date, date_1904);
                            if !text.is_empty() {
                                cells.insert((r, c), Cell::value(text, num));
                            }
                        }
                    }
                }
                0x00BD => {

                    if body.len() >= 10
                        && let (Some(r), Some(c_first)) = (u16_le(body, 0), u16_le(body, 2))
                    {
                        let r = r as usize;
                        let count = (body.len() - 6) / 6;
                        for k in 0..count {
                            let c = c_first as usize + k;
                            if r >= MAX_ROWS {
                                truncated_rows = true;
                                break;
                            }
                            if c >= MAX_COLS {
                                truncated_cols = true;
                                continue;
                            }
                            let off = 4 + k * 6;
                            if let (Some(xf), Some(rk)) = (u16_le(body, off), u32_le(body, off + 2)) {
                                let is_date = date_styles.get(xf as usize).copied().unwrap_or(false);
                                let (text, num) = format_excel_number(decode_rk(rk), is_date, date_1904);
                                if !text.is_empty() {
                                    cells.insert((r, c), Cell::value(text, num));
                                }
                            }
                        }
                    }
                }
                0x0205 => {

                    if let (Some(r), Some(c), Some(&val), Some(&is_err)) = (u16_le(body, 0), u16_le(body, 2), body.get(6), body.get(7)) {
                        let (r, c) = (r as usize, c as usize);
                        if r < MAX_ROWS && c < MAX_COLS && is_err == 0 {
                            cells.insert((r, c), Cell::value(if val != 0 { "TRUE" } else { "FALSE" }.into(), false));
                        }
                    }
                }
                0x0006 => {

                    pending_formula_rc = None;
                    if let (Some(r), Some(c), Some(xf), Some(res)) = (u16_le(body, 0), u16_le(body, 2), u16_le(body, 4), body.get(6..14)) {
                        let (r, c) = (r as usize, c as usize);
                        if r < MAX_ROWS && c < MAX_COLS {
                            if res[6] == 0xFF && res[7] == 0xFF {
                                match res[0] {
                                    0 => pending_formula_rc = Some((r, c)),
                                    1 => {
                                        cells.insert((r, c), Cell::value(if res[2] != 0 { "TRUE" } else { "FALSE" }.into(), false));
                                    }
                                    _ => {}
                                }
                            } else if let Some(bits) = u64_le(body, 6) {
                                let is_date = date_styles.get(xf as usize).copied().unwrap_or(false);
                                let (text, num) = format_excel_number(f64::from_bits(bits), is_date, date_1904);
                                if !text.is_empty() {
                                    cells.insert((r, c), Cell::value(text, num));
                                }
                            }
                        }
                    }
                }
                0x0207 => {

                    if let (Some((r, c)), Some((s, _))) = (pending_formula_rc.take(), read_biff_unicode_str(body, 0, false))
                        && !s.is_empty()
                    {
                        cells.insert((r, c), Cell::value(s, false));
                    }
                }
                0x00E5 => {

                    if let Some(n) = u16_le(body, 0) {
                        for k in 0..n as usize {
                            let off = 2 + k * 8;
                            if let (Some(r1), Some(r2), Some(c1), Some(c2)) =
                                (u16_le(body, off), u16_le(body, off + 2), u16_le(body, off + 4), u16_le(body, off + 6))
                            {
                                merges.push((r1 as usize, c1 as usize, r2 as usize, c2 as usize));
                            }
                        }
                    }
                }
                _ => {
                    if rt != 0x003C {
                        pending_formula_rc = None;
                    }
                }
            }
            idx += 1;
        }
        sheets.push(build_sheet(&name, cells, &merges, truncated_rows, truncated_cols));
    }
    (!sheets.is_empty()).then_some(Workbook { sheets })
}

fn col_label(mut c: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

fn esc_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(c),
        }
    }
    out
}

pub fn to_html(wb: &Workbook, title: &str) -> String {
    let mut out = String::with_capacity(4096);
    let _ = write!(
        out,
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>\
body{{font-family:-apple-system,BlinkMacSystemFont,\"PingFang SC\",\"Microsoft YaHei\",\"Segoe UI\",sans-serif;font-size:13px;line-height:1.45;margin:0;padding:12px;background:#fff;color:#1f2329;}}\
.tabs>input{{display:none;}}\
.tab-bar{{display:flex;flex-wrap:wrap;gap:4px;border-bottom:1px solid #d9dce0;margin-bottom:0;padding-left:2px;}}\
.tab-bar label{{display:inline-block;padding:6px 14px;border:1px solid #d9dce0;border-bottom:none;border-radius:6px 6px 0 0;background:#f5f6f7;color:#646a73;cursor:pointer;font-size:12px;user-select:none;}}\
.sheet{{display:none;overflow:auto;border:1px solid #d9dce0;background:#fff;}}\
.single .sheet{{display:block;border-radius:4px;}}\
.multi .sheet{{border-top:none;border-radius:0 0 4px 4px;}}\
table{{border-collapse:collapse;width:max-content;min-width:100%;}}\
th,td{{border:1px solid #e5e6eb;padding:5px 10px;vertical-align:top;max-width:360px;word-break:break-word;}}\
th{{background:#f5f6f7;color:#646a73;font-weight:600;text-align:center;font-size:12px;}}\
th.rn{{min-width:32px;width:36px;color:#8f959e;}}\
td.num{{text-align:right;font-variant-numeric:tabular-nums;}}\
tr:first-child td{{background:#fafbfc;}}\
.empty{{padding:28px;color:#8f959e;text-align:center;}}\
.note{{padding:8px 12px;font-size:12px;color:#8f959e;border-top:1px solid #eef0f3;background:#fafbfc;}}",
        esc_html(title)
    );
    let multi = wb.sheets.len() > 1;
    if multi {
        for i in 0..wb.sheets.len() {
            let _ = write!(
                out,
                "#s{i}:checked~.tab-bar label[for=\"s{i}\"]{{background:#fff;color:#1f2329;font-weight:600;border-bottom:1px solid #fff;margin-bottom:-1px;}}\
#s{i}:checked~.sheets #p{i}{{display:block;}}"
            );
        }
    }
    out.push_str("</style></head><body>");
    out.push_str(if multi { "<div class=\"tabs multi\">" } else { "<div class=\"tabs single\">" });
    if multi {
        for i in 0..wb.sheets.len() {
            let checked = if i == 0 { " checked" } else { "" };
            let _ = write!(out, "<input type=\"radio\" name=\"sheet\" id=\"s{i}\"{checked}>");
        }
        out.push_str("<div class=\"tab-bar\">");
        for (i, sheet) in wb.sheets.iter().enumerate() {
            let _ = write!(out, "<label for=\"s{i}\">{}</label>", esc_html(&sheet.name));
        }
        out.push_str("</div>");
    }
    out.push_str("<div class=\"sheets\">");
    for (i, sheet) in wb.sheets.iter().enumerate() {
        let _ = write!(out, "<div class=\"sheet\" id=\"p{i}\">");
        if sheet.rows.is_empty() || sheet.ncols == 0 {
            out.push_str("<div class=\"empty\">(空工作表)</div>");
        } else {
            out.push_str("<table><thead><tr><th class=\"rn\"></th>");
            for c in 0..sheet.ncols {
                let _ = write!(out, "<th>{}</th>", col_label(c));
            }
            out.push_str("</tr></thead><tbody>");
            for (r, row) in sheet.rows.iter().enumerate() {
                let _ = write!(out, "<tr><th class=\"rn\">{}</th>", r + 1);
                for cell in row {
                    if cell.covered {
                        continue;
                    }
                    out.push_str("<td");
                    if cell.numeric {
                        out.push_str(" class=\"num\"");
                    }
                    if cell.colspan > 1 {
                        let _ = write!(out, " colspan=\"{}\"", cell.colspan);
                    }
                    if cell.rowspan > 1 {
                        let _ = write!(out, " rowspan=\"{}\"", cell.rowspan);
                    }
                    out.push('>');
                    out.push_str(&esc_html(&cell.text));
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
            }
            out.push_str("</tbody></table>");
            if sheet.truncated_rows || sheet.truncated_cols {
                let _ = write!(out, "<div class=\"note\">仅预览前 {MAX_ROWS} 行 / {MAX_COLS} 列，请用系统应用打开查看完整内容</div>");
            }
        }
        out.push_str("</div>");
    }
    out.push_str("</div></div></body></html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        crate::siyuan::zip::pack(files)
    }

    #[test]
    fn parses_strict_and_transitional_ooxml_with_shared_strings_dates_and_merges() {
        let zip = pack_zip(&[
            (
                "_rels/.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0"?><workbook xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main" xmlns:r="http://purl.oclc.org/ooxml/officeDocument/relationships"><sheets><sheet name="财务" sheetId="1" r:id="rId1"/><sheet name="说明" sheetId="2" r:id="rId2"/></sheets></workbook>"#.as_bytes(),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<?xml version="1.0"?><sst xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><si><t>项目</t></si><si><r><t>总</t></r><r><t>计</t></r></si></sst>"#.as_bytes(),
            ),
            (
                "xl/styles.xml",
                br#"<?xml version="1.0"?><styleSheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0"?><worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>金额</t></is></c><c r="C1" s="1"><v>46023</v></c></row><row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>1280.5</v></c></row></sheetData><mergeCells><mergeCell ref="A2:A2"/></mergeCells></worksheet>"#.as_bytes(),
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<?xml version="1.0"?><worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>备注</t></is></c></row></sheetData></worksheet>"#.as_bytes(),
            ),
        ]);
        assert!(prefers_local_html_preview("strict.xlsx", &zip));
        let wb = parse_bytes("strict.xlsx", &zip).unwrap();
        assert_eq!(wb.sheets.len(), 2);
        assert_eq!(wb.sheets[0].name, "财务");
        assert_eq!(wb.sheets[0].rows[0][0].text, "项目");
        assert_eq!(wb.sheets[0].rows[0][1].text, "金额");
        assert_eq!(wb.sheets[0].rows[0][2].text, "2026-01-01");
        assert_eq!(wb.sheets[0].rows[1][0].text, "总计");
        assert_eq!(wb.sheets[0].rows[1][1].text, "1280.5");
        assert!(wb.sheets[0].rows[1][1].numeric);
        assert_eq!(wb.sheets[1].name, "说明");
        let html = to_html(&wb, "strict.xlsx");
        assert!(html.contains("财务") && html.contains("说明") && html.contains("1280.5"));
    }

    #[test]
    fn parses_html_xml_csv_misnamed_as_xls_and_ods() {
        let html_xls = b"<table><tr><th colspan=\"2\">Report</th></tr><tr><td>A</td><td>42</td></tr></table>";
        assert!(prefers_local_html_preview("export.xls", html_xls));
        let wb = parse_bytes("export.xls", html_xls).unwrap();
        assert_eq!(wb.sheets[0].rows[0][0].text, "Report");
        assert_eq!(wb.sheets[0].rows[0][0].colspan, 2);
        assert_eq!(wb.sheets[0].rows[1][1].text, "42");

        let xml_xls = br#"<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="Data"><Table><Row><Cell><Data ss:Type="String">Key</Data></Cell><Cell ss:Index="3"><Data ss:Type="Number">99</Data></Cell></Row></Table></Worksheet></Workbook>"#;
        assert!(prefers_local_html_preview("legacy.xls", xml_xls));
        let wb2 = parse_bytes("legacy.xls", xml_xls).unwrap();
        assert_eq!(wb2.sheets[0].name, "Data");
        assert_eq!(wb2.sheets[0].rows[0][0].text, "Key");
        assert_eq!(wb2.sheets[0].rows[0][2].text, "99");

        let csv_xls = "姓名,分数\n\"张,三\",98.5\n".as_bytes();
        assert!(prefers_local_html_preview("scores.xls", csv_xls));
        let wb3 = parse_bytes("scores.xls", csv_xls).unwrap();
        assert_eq!(wb3.sheets[0].rows[1][0].text, "张,三");
        assert_eq!(wb3.sheets[0].rows[1][1].text, "98.5");

        let ods = pack_zip(&[(
            "content.xml",
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="ODS表"><table:table-row><table:table-cell><text:p>甲</text:p></table:table-cell><table:table-cell table:number-columns-repeated="2"><text:p>乙</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#.as_bytes(),
        )]);
        assert!(prefers_local_html_preview("sheet.ods", &ods));
        let wb4 = parse_bytes("sheet.ods", &ods).unwrap();
        assert_eq!(wb4.sheets[0].name, "ODS表");
        assert_eq!(wb4.sheets[0].rows[0][0].text, "甲");
        assert_eq!(wb4.sheets[0].rows[0][1].text, "乙");
        assert_eq!(wb4.sheets[0].rows[0][2].text, "乙");
    }

    #[test]
    fn parses_biff8_xls_stream() {

        fn rec(rt: u16, body: &[u8]) -> Vec<u8> {
            let mut v = Vec::with_capacity(4 + body.len());
            v.extend_from_slice(&rt.to_le_bytes());
            v.extend_from_slice(&(body.len() as u16).to_le_bytes());
            v.extend_from_slice(body);
            v
        }
        let mut globals = Vec::new();
        globals.extend(rec(0x0809, &[0x00, 0x06, 0x05, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        let bs_pos = globals.len();

        globals.extend(rec(0x0085, &[0, 0, 0, 0, 0, 0, 2, 0, b'S', b'1']));

        let mut sst_body = Vec::new();
        sst_body.extend_from_slice(&1u32.to_le_bytes());
        sst_body.extend_from_slice(&1u32.to_le_bytes());
        sst_body.extend_from_slice(&5u16.to_le_bytes());
        sst_body.push(0);
        sst_body.extend_from_slice(b"Hello");
        globals.extend(rec(0x00FC, &sst_body));
        globals.extend(rec(0x000A, &[]));

        let sheet_off = globals.len() as u32;
        globals[bs_pos + 4..bs_pos + 8].copy_from_slice(&sheet_off.to_le_bytes());

        let mut stream = globals;
        stream.extend(rec(0x0809, &[0x00, 0x06, 0x10, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));

        let mut ls = Vec::new();
        ls.extend_from_slice(&0u16.to_le_bytes());
        ls.extend_from_slice(&0u16.to_le_bytes());
        ls.extend_from_slice(&0u16.to_le_bytes());
        ls.extend_from_slice(&0u32.to_le_bytes());
        stream.extend(rec(0x00FD, &ls));

        let mut rk = Vec::new();
        rk.extend_from_slice(&0u16.to_le_bytes());
        rk.extend_from_slice(&1u16.to_le_bytes());
        rk.extend_from_slice(&0u16.to_le_bytes());
        rk.extend_from_slice(&((42u32 << 2) | 0x02).to_le_bytes());
        stream.extend(rec(0x027E, &rk));
        stream.extend(rec(0x000A, &[]));

        let stream_len = stream.len().max(4096);
        stream.resize(stream_len, 0);
        let stream_sectors = stream_len.div_ceil(512);

        let mut cfb = vec![0u8; 512 * (1 + 2 + stream_sectors)];
        cfb[0..8].copy_from_slice(OLE2_MAGIC);
        cfb[24..26].copy_from_slice(&0x003Eu16.to_le_bytes());
        cfb[26..28].copy_from_slice(&0x0003u16.to_le_bytes());
        cfb[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
        cfb[30..32].copy_from_slice(&9u16.to_le_bytes());
        cfb[32..34].copy_from_slice(&6u16.to_le_bytes());
        cfb[44..48].copy_from_slice(&1u32.to_le_bytes());
        cfb[48..52].copy_from_slice(&1u32.to_le_bytes());
        cfb[56..60].copy_from_slice(&4096u32.to_le_bytes());
        cfb[60..64].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        cfb[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        for i in 0..109 {
            let v: u32 = if i == 0 { 0 } else { 0xFFFF_FFFF };
            cfb[76 + i * 4..80 + i * 4].copy_from_slice(&v.to_le_bytes());
        }

        let fat = &mut cfb[512..1024];
        for c in fat.as_chunks_mut::<4>().0 {
            *c = 0xFFFF_FFFFu32.to_le_bytes();
        }
        fat[0..4].copy_from_slice(&0xFFFF_FFFDu32.to_le_bytes());
        fat[4..8].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        for s in 0..stream_sectors {
            let cur = 2 + s;
            let next: u32 = if s + 1 < stream_sectors { (cur + 1) as u32 } else { 0xFFFF_FFFE };
            fat[cur * 4..cur * 4 + 4].copy_from_slice(&next.to_le_bytes());
        }

        let dir = &mut cfb[1024..1536];
        let write_name = |dst: &mut [u8], s: &str| {
            let u16s: Vec<u16> = s.encode_utf16().chain([0]).collect();
            for (i, ch) in u16s.iter().enumerate() {
                dst[i * 2..i * 2 + 2].copy_from_slice(&ch.to_le_bytes());
            }
            dst[64..66].copy_from_slice(&((u16s.len() * 2) as u16).to_le_bytes());
        };
        write_name(&mut dir[0..128], "Root Entry");
        dir[66] = 5;
        dir[116..120].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        write_name(&mut dir[128..256], "Workbook");
        dir[128 + 66] = 2;
        dir[128 + 116..128 + 120].copy_from_slice(&2u32.to_le_bytes());
        dir[128 + 120..128 + 124].copy_from_slice(&(stream_len as u32).to_le_bytes());

        cfb[1536..1536 + stream.len()].copy_from_slice(&stream);

        let wb = parse_bytes("legacy.xls", &cfb).unwrap();
        assert_eq!(wb.sheets.len(), 1);
        assert_eq!(wb.sheets[0].name, "S1");
        assert_eq!(wb.sheets[0].rows[0][0].text, "Hello");
        assert_eq!(wb.sheets[0].rows[0][1].text, "42");
    }

    #[test]
    fn fast_skips_20k_ooxml_rows_while_preserving_merges() {
        let mut sheet_xml = String::from(
            "<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
        );
        for r in 1..=20_000usize {
            let _ = write!(sheet_xml, "<row r=\"{r}\"><c r=\"A{r}\"><v>{r}</v></c><c r=\"B{r}\"><v>{}</v></c></row>", r * 10);
        }
        sheet_xml.push_str("</sheetData><mergeCells count=\"2\"><mergeCell ref=\"A1:B2\"/><mergeCell ref=\"A1000:B1001\"/></mergeCells></worksheet>");
        let zip = pack_zip(&[
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
            ),
            (
                "xl/workbook.xml",
                br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Big" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", sheet_xml.as_bytes()),
        ]);
        let wb = parse_bytes("big.xlsx", &zip).unwrap();
        assert_eq!(wb.sheets.len(), 1);
        let sheet = &wb.sheets[0];
        assert!(sheet.truncated_rows);
        assert_eq!(sheet.rows.len(), MAX_ROWS);
        assert_eq!(sheet.rows[0][0].text, "1");
        assert_eq!(sheet.rows[0][0].colspan, 2);
        assert_eq!(sheet.rows[0][0].rowspan, 2);
        assert!(sheet.rows[0][1].covered && sheet.rows[1][0].covered && sheet.rows[1][1].covered);
        assert_eq!(sheet.rows[MAX_ROWS - 1][0].text, MAX_ROWS.to_string());
        assert_eq!(sheet.rows[MAX_ROWS - 1][1].text, (MAX_ROWS * 10).to_string());
    }
}
