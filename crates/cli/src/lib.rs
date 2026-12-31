mod app_control;
mod blocks;
mod boards;
mod clip;
mod comments;
mod entries;
mod fail;
mod help;
mod history;
mod js;
mod library;
mod mcp;
mod output;
mod session;
mod sync;
mod table_schema;
mod tables;

use std::collections::HashMap;
use std::io::{IsTerminal, Read};

use serde_json::{Value, json};

use fail::{R, fail};
use session::Session;

pub const GUIDE: &str = include_str!("../../../skills/oh-my-notes/references/guide.md");

const READ_CAP: u64 = 40_000;

pub struct Args {
    pos: Vec<String>,
    opt: HashMap<String, Vec<String>>,
    flags: Vec<String>,
}

const FLAGS: &[&str] = &["force", "json", "dry-run", "section", "no-heading", "recursive", "done", "undone", "markdown", "start", "end", "help", "version", "replace", "full", "any", "create-fields", "two-way", "single", "stats", "open", "trash", "seq-auto", "no-seq-auto", "relative", "all", "regex", "device", "merge", "everywhere", "token-stdin", "wrangler", "page", "solved", "history", "duplicates", "deleted", "internal", "off", "now", "exact", "qr", "chinese", "override-protect", "uri", "include-secrets", "no-options", "no-encryption", "no-status-bar", "no-images", "app"];

pub fn parse(raw: Vec<String>) -> R<Args> {
    let a = parse_as(raw.clone(), false)?;
    if a.pos.first().map(String::as_str) == Some("table") { parse_as(raw, true) } else { Ok(a) }
}

fn parse_as(raw: Vec<String>, table: bool) -> R<Args> {
    let mut a = Args { pos: vec![], opt: HashMap::new(), flags: vec![] };
    let mut it = raw.into_iter().peekable();
    while let Some(s) = it.next() {
        if s == "--" { a.pos.extend(it.by_ref()); break; }
        let name = match s.as_str() { "-r" => Some("recursive".to_string()), "-e" => Some("code".to_string()), "-h" => Some("help".to_string()), _ => s.strip_prefix("--").filter(|n| !n.is_empty()).map(str::to_string) };
        match name {
            Some(n) if n.contains('=') => { let (k, v) = n.split_once('=').unwrap(); a.opt.entry(k.to_string()).or_default().push(v.to_string()); }
            Some(n) if table && n == "stats" && it.peek().is_some_and(|v| !v.starts_with("--") && (a.pos.len() >= 2 || v.contains('=') || v.split(',').all(|x| tables::stat_named(x).is_some()))) => { let v = it.next().unwrap(); a.opt.entry(n).or_default().push(v); }
            Some(n) if FLAGS.contains(&n.as_str()) && !(table && matches!(n.as_str(), "start" | "end")) => a.flags.push(n),
            Some(n) if n == "email" && it.peek().is_none_or(|v| v.starts_with("--")) => a.flags.push(n),
            Some(n) => { let v = it.next().ok_or_else(|| fail("usage", format!("--{n} needs a value")))?; a.opt.entry(n).or_default().push(v); }
            None => a.pos.push(s),
        }
    }
    if let Some(f) = a.opt.get_mut("format") && let Some(i) = f.iter().rposition(|x| matches!(x.as_str(), "json" | "text")) {
        if f.remove(i) == "json" { a.flags.push("json".into()); }
        if f.is_empty() { a.opt.remove("format"); }
    }
    Ok(a)
}

pub fn wants_json(raw: &[String]) -> bool { raw.iter().any(|s| s == "--json" || s == "--format=json") || raw.windows(2).any(|w| w[0] == "--format" && w[1] == "json") }

impl Args {
    fn has(&self, f: &str) -> bool { self.flags.iter().any(|x| x == f) }
    fn get(&self, k: &str) -> Option<&str> { self.opt.get(k).and_then(|v| v.last()).map(String::as_str) }
    fn all(&self, k: &str) -> &[String] { self.opt.get(k).map_or(&[], Vec::as_slice) }
    fn nth(&self, i: usize, what: &str) -> R<&str> { self.pos.get(i).map(String::as_str).ok_or_else(|| fail("usage", format!("missing {what}")).hint("`omn help COMMAND` shows how to call it")) }
}

pub struct Input {
    buffered: Option<String>,
    allow_stdin: bool,
}

impl Input {
    pub fn stdin() -> Self { Self { buffered: None, allow_stdin: true } }
    pub fn buffered(s: Option<String>) -> Self { Self { buffered: s, allow_stdin: false } }
    pub(crate) fn is_interactive(&self) -> bool { self.allow_stdin && std::io::stdin().is_terminal() }

    pub(crate) fn text(&mut self) -> R<String> {
        if let Some(s) = self.buffered.take() { return Ok(s); }
        if !self.allow_stdin {
            return Err(fail("usage", "`-` requires input via the `stdin` parameter (standard input is unavailable in MCP mode)"));
        }
        if std::io::stdin().is_terminal() { return Err(fail("usage", "`-` reads standard input, and nothing is piped in")); }
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    }

    pub(crate) fn prompt_or_stdin(&mut self, what: &str) -> R<String> {
        if let Some(s) = self.buffered.take() { return Ok(s); }
        if !self.allow_stdin {
            return Err(fail("usage", format!("reading {what} from stdin is unavailable in MCP mode; pass the `stdin` parameter or a direct argument")));
        }
        if std::io::stdin().is_terminal() {
            eprintln!("Paste {what}, then press Return:");
            let mut l = String::new();
            std::io::stdin().read_line(&mut l)?;
            return Ok(l);
        }
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    }

    fn value(&mut self, a: &Args, k: &str) -> R<Option<String>> {
        match a.get(k) { Some("-") => Ok(Some(self.text()?)), Some(s) => Ok(Some(s.to_string())), None => Ok(None) }
    }

    fn json(&mut self, a: &Args, k: &str) -> R<Option<Value>> {
        match self.value(a, k)? { Some(s) => serde_json::from_str(&s).map(Some).map_err(|e| fail("bad_args", format!("--{k}: not JSON: {e}"))), None => Ok(None) }
    }
}

fn done(a: &Args) -> Option<bool> { if a.has("done") { Some(true) } else if a.has("undone") { Some(false) } else { None } }

fn seq_auto(a: &Args) -> R<Option<bool>> {
    if a.get("no-seq-auto").is_some() { return Err(fail("usage", "--no-seq-auto takes no value").hint("write --no-seq-auto alone, or --seq-auto=false")); }
    let value = match a.get("seq-auto") {
        None => None,
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(x) => return Err(fail("usage", format!("--seq-auto={x}: write true or false, or use the flag alone"))),
    };
    let on = a.has("seq-auto") || value == Some(true);
    let off = a.has("no-seq-auto") || value == Some(false);
    if on && off { return Err(fail("usage", "--seq-auto and --no-seq-auto contradict each other").hint("give one of them")); }
    Ok(if on { Some(true) } else if off { Some(false) } else { None })
}

fn put(v: &mut Value, k: &str, x: Option<impl Into<Value>>) { if let Some(x) = x { v[k] = x.into(); } }

fn cells(a: &Args) -> R<Option<Value>> {
    if a.all("set").is_empty() { return Ok(None); }
    let mut o = serde_json::Map::new();
    for kv in a.all("set") {
        let (k, v) = kv.split_once('=').ok_or_else(|| fail("usage", format!("--set {kv:?}: write Field=Value")))?;
        o.insert(k.trim().to_string(), json!(v));
    }
    Ok(Some(Value::Object(o)))
}

const WRITES: &[&str] = &["insert", "replace", "remove", "move", "set", "create", "mkdir", "rename", "mv", "trash", "pin", "unpin", "lock", "unlock", "duplicate", "template_new", "template_save", "restore", "untrash", "import", "table_add", "table_update", "table_delete",
    "table_field_add", "table_field_change", "table_field_delete", "table_view_add", "table_view_set", "table_view_rename", "table_view_delete", "table_new", "table_rename", "table_remove", "table_import", "board_add", "board_remove", "guide_import",
    "trash_purge", "settings", "props", "convert", "replace_text", "tidy_spacing", "table_duplicate", "table_move", "table_field_duplicate", "board_act", "board_set", "version_save", "version_label", "version_copy", "assets_clean",
    "comment_add", "comment_reply", "comment_edit", "comment_react", "comment_solve", "comment_reopen", "comment_delete"];

fn rows_where(v: &mut Value, a: &Args) {
    if !a.all("where").is_empty() { v["where"] = json!(a.all("where")); }
    if a.has("any") { v["any"] = json!(true); }
    put(v, "view", a.get("view"));
}

fn list(v: &mut Value, a: &Args, opt: &str, key: &str) {
    let all: Vec<String> = a.all(opt).iter().flat_map(|s| s.split(',')).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    if !all.is_empty() { v[key] = json!(all); }
}

fn csv_arg(a: &Args, input: &mut Input) -> R<Option<String>> {
    match a.get("csv") {
        None => Ok(None),
        Some("-") => input.text().map(Some),
        Some(t) if t.contains('\n') => Ok(Some(t.to_string())),
        Some(f) => std::fs::read_to_string(f).map(Some).map_err(|e| fail("io", format!("{f}: {e}"))),
    }
}

fn table_calls(sub: &str, a: &mut Args, input: &mut Input, v: &mut Value) -> R<&'static str> {
    let two = |a: &Args, what: &str| -> R<String> { a.nth(1, what).map(str::to_string) };
    let leaf = if matches!(sub, "field" | "view") {
        match a.pos.first().map(String::as_str) {
            Some(x @ ("add" | "change" | "set" | "rename" | "duplicate" | "copy" | "delete" | "rm" | "remove")) => { let x = x.to_string(); a.pos.remove(0); Some(x) }
            _ if sub == "view" => None,
            _ => return Err(fail("usage", "omn table field add|change|rename|duplicate|delete DOC …")),
        }
    } else { None };
    let a = &*a;
    v["doc"] = json!(a.nth(0, "a document")?);
    v["split"] = json!(true);
    put(v, "table", a.get("table"));
    put(v, "rev", a.get("expect-rev"));
    Ok(match (sub, leaf.as_deref()) {
        ("field", Some("add")) => {
            v["name"] = json!(two(a, "the new field's name")?);
            put(v, "type", a.get("type")); list(v, a, "options", "options"); put(v, "formula", a.get("formula")); put(v, "link", a.get("link"));
            put(v, "lookup", a.get("lookup")); put(v, "rollup", a.get("rollup")); put(v, "format", a.get("format")); put(v, "after", a.get("after")); put(v, "description", a.get("description"));
            if a.has("two-way") { v["two_way"] = json!(true); }
            if a.has("single") { v["single"] = json!(true); }
            "table_field_add"
        }
        ("field", Some("change" | "set")) => {
            v["field"] = json!(two(a, "the field's name")?);
            for k in ["name", "type", "formula", "link", "lookup", "rollup", "format", "description"] { put(v, k, a.get(k)); }
            if a.get("options").is_some() { v["options"] = json!(a.all("options").iter().flat_map(|s| s.split(',')).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>()); }
            list(v, a, "add-option", "add_options"); list(v, a, "remove-option", "remove_options"); list(v, a, "rename-option", "rename_options");
            if a.has("single") { v["single"] = json!(true); }
            "table_field_change"
        }
        ("field", Some("rename")) => { v["field"] = json!(two(a, "the field's name")?); v["name"] = json!(a.nth(2, "the new name")?); "table_field_change" }
        ("field", Some("duplicate" | "copy")) => { v["field"] = json!(two(a, "the field's name")?); "table_field_duplicate" }
        ("field", Some(_)) => { if a.pos.len() < 2 { return Err(fail("usage", "table field delete needs field names")); } v["fields"] = json!(a.pos[1..]); "table_field_delete" }
        ("view", None) => "table_views",
        ("view", Some("add")) => { v["name"] = json!(two(a, "the new view's name")?); put(v, "kind", a.get("kind")); "table_view_add" }
        ("view", Some("rename")) => { v["view"] = json!(two(a, "the view's name")?); v["name"] = json!(a.nth(2, "the new name")?); "table_view_rename" }
        ("view", Some("set" | "change")) => {
            v["view"] = json!(two(a, "the view's name")?);
            if !a.all("where").is_empty() { v["where"] = json!(a.all("where")); }
            if a.has("any") { v["any"] = json!(true); }
            if !a.all("sort").is_empty() { v["sort"] = json!(a.all("sort")); }
            if !a.all("group").is_empty() { v["group"] = json!(a.all("group")); }
            for (o, k) in [("hide", "hide"), ("show", "show"), ("wrap", "wrap"), ("nowrap", "nowrap"), ("order", "order"), ("clear", "clear"), ("stats", "stats"), ("required", "required")] { list(v, a, o, k); }
            for k in ["stack", "date", "end", "scale", "desc"] { put(v, k, a.get(k)); }
            "table_view_set"
        }
        ("view", Some(_)) => { v["view"] = json!(two(a, "the view's name")?); "table_view_delete" }
        ("new", _) => { v["name"] = json!(two(a, "the new table's name")?); list(v, a, "fields", "fields"); put(v, "csv", csv_arg(a, input)?); v.as_object_mut().unwrap().remove("table"); "table_new" }
        ("rename", _) => { v["table"] = json!(two(a, "the table's name")?); v["name"] = json!(a.nth(2, "the new name")?); "table_rename" }
        ("remove", _) => { v["table"] = json!(two(a, "the table's name")?); if a.has("force") { v["force"] = json!(true); } "table_remove" }
        _ => {
            put(v, "csv", csv_arg(a, input)?);
            if let Some(r) = input.json(a, "rows")? { v["rows"] = r; }
            if v.get("csv").is_none() && v.get("rows").is_none() { return Err(fail("usage", "table import needs --csv FILE|- or --rows JSON|-")); }
            if a.has("create-fields") { v["create_fields"] = json!(true); }
            "table_import"
        }
    })
}

fn to_calls(cmd: &str, a: &mut Args, input: &mut Input) -> R<(Vec<(String, Value)>, bool)> {
    let mut v = json!({});
    let sub = match (cmd, a.pos.first().map(String::as_str)) {
        ("table", Some(s @ ("add" | "update" | "delete" | "rm" | "duplicate" | "copy" | "move" | "field" | "view" | "new" | "rename" | "remove" | "import"))) | ("board", Some(s @ ("add" | "rm" | "remove" | "set" | "duplicate" | "front" | "back" | "forward" | "backward" | "group" | "ungroup" | "align" | "distribute" | "flip" | "lock" | "unlock"))) | ("template", Some(s @ "save")) => { let s = s.to_string(); a.pos.remove(0); Some(s) }
        _ => None,
    };
    if cmd == "table" && let Some(s @ ("field" | "view" | "new" | "rename" | "remove" | "import")) = sub.as_deref() {
        let op = table_calls(s, a, input, &mut v)?;
        return Ok((vec![(op.to_string(), v)], WRITES.contains(&op)));
    }
    let a = &*a;
    let place = |v: &mut Value| { for k in ["after", "before", "into"] { put(v, k, a.get(k)); } put(v, "end_of", a.get("end-of")); put(v, "to", ["start", "end"].into_iter().find(|f| a.has(f))); };
    let with_doc = |v: &mut Value, need_ref: bool| -> R<()> {
        v["doc"] = json!(a.nth(0, "a document")?);
        v["split"] = json!(true);
        if need_ref { v["need_ref"] = json!(true); }
        let second = (need_ref || matches!(cmd, "read" | "cat" | "blocks")) && a.pos.len() == 2;
        put(v, "at", a.get("at").map(str::to_string).or(second.then(|| a.pos[1].clone())));
        put(v, "rev", a.get("expect-rev"));
        if a.has("section") { v["section"] = json!(true); }
        if a.has("no-heading") { v["section"] = json!(true); v["heading"] = json!(false); }
        Ok(())
    };
    let num = |k: &str| a.get(k).and_then(|n| n.parse::<u64>().ok());
    let op = match (cmd, sub.as_deref()) {
        ("ls", _) => { put(&mut v, "folder", a.pos.first().cloned()); if a.has("recursive") { v["recursive"] = json!(true); } put(&mut v, "kind", a.get("kind")); put(&mut v, "sort", a.get("sort")); "ls" }
        ("find" | "search", _) => { if a.pos.is_empty() { return Err(fail("usage", "find needs a query")); } v["query"] = json!(a.pos.join(" ")); put(&mut v, "folder", a.get("in")); put(&mut v, "limit", num("limit")); "find" }
        ("outline", _) => { with_doc(&mut v, false)?; "outline" }
        ("comments", _) => {
            if let Some(d) = a.pos.first() { v["doc"] = json!(d); v["split"] = json!(true); }
            put(&mut v, "folder", a.get("in"));
            put(&mut v, "status", a.get("status").or(a.has("all").then_some("all")).or(a.has("solved").then_some("solved")));
            "comments"
        }
        ("comment", _) => {
            let text = |from: usize, input: &mut Input| -> R<Option<String>> { Ok(match input.value(a, "text")? { Some(t) => Some(t), None => (a.pos.len() > from).then(|| a.pos[from..].join(" ")) }) };
            if let Some(w @ ("reply" | "edit" | "react" | "solve" | "resolve" | "reopen" | "delete" | "rm")) = a.pos.first().map(String::as_str) {
                let mut v = json!({ "doc": a.nth(1, "a document")?, "split": true, "id": a.nth(2, "a comment id (from `omn comments DOC`)")? });
                put(&mut v, "text", text(3, input)?);
                put(&mut v, "reply", a.get("reply")); put(&mut v, "author", a.get("author")); put(&mut v, "rev", a.get("expect-rev"));
                let op = match w { "reply" => "comment_reply", "edit" => "comment_edit", "react" => "comment_react", "solve" | "resolve" => "comment_solve", "reopen" => "comment_reopen", _ => "comment_delete" };
                return Ok((vec![(op.to_string(), v)], true));
            }
            v["doc"] = json!(a.nth(0, "a document")?);
            v["split"] = json!(true);
            put(&mut v, "text", text(1, input)?);
            for k in ["quote", "occurrence", "author", "at"] { put(&mut v, k, a.get(k)); }
            put(&mut v, "rev", a.get("expect-rev"));
            if a.has("page") { v["page"] = json!(true); }
            "comment_add"
        }
        ("read" | "cat", _) => {
            with_doc(&mut v, false)?;
            put(&mut v, "as", a.get("as"));
            match num("max-chars") { Some(0) => {} Some(n) => v["max_chars"] = json!(n), None => v["max_chars"] = json!(READ_CAP) }
            "read"
        }
        ("blocks", _) => { with_doc(&mut v, false)?; put(&mut v, "kind", a.get("kind")); put(&mut v, "grep", a.get("grep")); put(&mut v, "done", done(a)); "blocks" }
        ("links", _) => { with_doc(&mut v, false)?; "links" }
        ("path", _) => { v["doc"] = json!(a.nth(0, "a document or folder")?); if a.has("relative") { v["relative"] = json!(true); } "path" }
        ("check", _) => "check",
        ("history", _) if a.pos.len() >= 2 && matches!(a.pos[0].as_str(), "save" | "label" | "name" | "delete" | "rm" | "copy") => {
            let what = a.pos[0].clone();
            let mut v = json!({ "doc": a.pos[1], "split": true });
            put(&mut v, "rev", a.get("expect-rev"));
            let op = match what.as_str() {
                "save" => { put(&mut v, "label", a.get("label")); "version_save" }
                "label" | "name" => { v["version"] = json!(a.nth(2, "a version (from `omn history DOC`)")?); put(&mut v, "label", a.pos.get(3).cloned().or(a.get("label").map(str::to_string))); "version_label" }
                "delete" | "rm" => return Err(fail("unsupported", "deleting document version history is not supported to ensure rollback safety").hint("configure retention duration with `omn settings --history-retention-days DAYS` (0 = forever)")),
                _ => { v["version"] = json!(a.nth(2, "a version (from `omn history DOC`)")?); put(&mut v, "title", a.pos.get(3).cloned()); "version_copy" }
            };
            return Ok((vec![(op.to_string(), v)], true));
        }
        ("history", _) => { with_doc(&mut v, false)?; put(&mut v, "version", a.pos.get(1).cloned()); "history" }
        ("restore", _) => { with_doc(&mut v, false)?; v["version"] = json!(a.nth(1, "a version (from `omn history DOC`)")?); "restore" }
        ("trash", _) => match a.pos.first().map(String::as_str) {
            None | Some("ls" | "list") => "trash_list",
            Some(w @ ("purge" | "empty" | "delete")) => {
                let all = w == "empty" || a.has("all");
                if !all && a.pos.len() < 2 { return Err(fail("usage", "omn trash purge NAME… --force | omn trash empty --force")); }
                let flags = |mut v: Value| { if a.has("force") { v["force"] = json!(true); }
                if a.has("dry-run") { v["dry_run"] = json!(true); } v };
                let calls = if all { vec![("trash_purge".to_string(), flags(json!({ "all": true })))] } else { a.pos[1..].iter().map(|n| ("trash_purge".to_string(), flags(json!({ "name": n })))).collect() };
                return Ok((calls, true));
            }
            Some(x) => return Err(fail("usage", format!("unknown trash command {x:?}")).hint("omn trash [purge NAME… | empty] — `omn rm DOC` moves a document there, `omn untrash NAME` brings it back")),
        },
        ("settings", _) => {
            put(&mut v, "folder", a.get("in"));
            put(&mut v, "trash_days", num("trash-days"));
            if let Some(raw) = a.get("history-retention-days") {
                let d = raw.parse::<u64>().map_err(|_| fail("bad_args", "--history-retention-days: 0 (forever) or positive number of days"))?;
                v["history_retention_days"] = json!(d);
            }
            if !a.all("set").is_empty() { v["set"] = json!(a.all("set")); }
            "settings"
        }
        ("info", _) => { with_doc(&mut v, false)?; "info" }
        ("props", _) => {
            with_doc(&mut v, false)?;
            for (o, k) in [("icon", "icon"), ("cover", "cover"), ("width", "width"), ("reading", "reading"), ("refs", "refs"), ("outline", "outline"), ("info-row", "info_row")] { put(&mut v, k, a.get(o)); }
            put(&mut v, "yaml", a.get("yaml"));
            for k in ["set", "unset", "type", "add", "remove", "rename"] { if !a.all(k).is_empty() { v[k] = json!(a.all(k)); } }
            for (o, k) in [("cover-x", "cover_x"), ("cover-y", "cover_y")] { if let Some(x) = a.get(o) { v[k] = json!(x.parse::<f64>().map_err(|_| fail("bad_args", format!("--{o}: a number from -1 to 1")))?); } }
            "props"
        }
        ("convert", _) => {
            with_doc(&mut v, false)?;
            v["to"] = json!(a.get("to").or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "omn convert DOC --to md|doc"))?);
            if a.has("force") { v["force"] = json!(true); }
            if a.has("dry-run") { v["dry_run"] = json!(true); }
            "convert"
        }
        ("tidy-spacing" | "spacing", _) => { with_doc(&mut v, false)?; "tidy_spacing" }
        ("replace-text" | "substitute", _) => {
            with_doc(&mut v, false)?;
            v["find"] = json!(a.get("find").or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "omn replace-text DOC FIND WITH [--regex]"))?);
            v["with"] = json!(a.get("with").or(a.pos.get(2).map(String::as_str)).unwrap_or(""));
            if a.has("regex") { v["regex"] = json!(true); }
            "replace_text"
        }
        ("export", _) => {
            with_doc(&mut v, false)?;
            v["to"] = json!(a.get("to").or(a.get("o")).or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "omn export DOC --to FILE.md|FILE.svg [--all] [--force]"))?);
            for f in ["all", "force"] { if a.has(f) { v[f] = json!(true); } }
            "export"
        }
        ("assets", _) => match a.pos.first().map(String::as_str) {
            None | Some("ls" | "list") => "assets",
            Some("clean") => { if a.pos.len() > 1 { v["names"] = json!(a.pos[1..]); } "assets_clean" }
            Some(x) => return Err(fail("usage", format!("unknown assets command {x:?}")).hint("omn assets [clean [NAME…]]")),
        },
        ("untrash", _) => {
            a.nth(0, "a title or id from `omn trash`")?;
            return Ok((a.pos.iter().map(|n| ("untrash".to_string(), json!({ "name": n }))).collect(), true));
        }
        ("guide", _) => { put(&mut v, "folder", a.get("in")); put(&mut v, "lang", a.get("lang")); "guide_import" }
        ("import", _) => {
            if a.pos.is_empty() { return Err(fail("usage", "import needs files")); }
            let calls = a.pos.iter().map(|p| { let mut v = json!({ "path": p }); put(&mut v, "folder", a.get("in")); ("import".to_string(), v) }).collect();
            return Ok((calls, true));
        }
        ("table", None) => {
            with_doc(&mut v, false)?; put(&mut v, "table", a.get("table")); put(&mut v, "limit", num("limit")); put(&mut v, "offset", num("offset"));
            rows_where(&mut v, a);
            if !a.all("sort").is_empty() { v["sort"] = json!(a.all("sort")); }
            if !a.all("group").is_empty() { v["group"] = json!(a.all("group")); }
            list(&mut v, a, "fields", "fields");
            put(&mut v, "as", a.get("as"));
            if a.has("stats") { v["stats"] = json!(true); } else if let Some(s) = a.get("stats") { v["stats"] = json!(s); }
            "table"
        }
        ("table", Some("add")) => {
            with_doc(&mut v, false)?; put(&mut v, "table", a.get("table"));
            v["rows"] = match (input.json(a, "rows")?, cells(a)?) { (Some(r), _) | (None, Some(r)) => r, _ => return Err(fail("usage", "table add needs --set Field=Value (repeatable) or --rows JSON|-")) };
            "table_add"
        }
        ("table", Some("update")) => {
            with_doc(&mut v, false)?; put(&mut v, "table", a.get("table"));
            match (input.json(a, "rows")?, cells(a)?) {
                (Some(r), _) => v["rows"] = r,
                (None, Some(c)) if !a.all("where").is_empty() => { rows_where(&mut v, a); v["set"] = c; }
                (None, Some(c)) => { v["row"] = json!(a.nth(1, "a row id (r12), or --where conditions")?); v["set"] = c; }
                _ => return Err(fail("usage", "table update needs ROW --set Field=Value, --where COND --set Field=Value, or --rows JSON|- with an _id on each")),
            }
            "table_update"
        }
        ("table", Some(s @ ("duplicate" | "copy" | "move"))) => {
            let s = s.to_string();
            with_doc(&mut v, false)?; put(&mut v, "table", a.get("table"));
            if a.pos.len() >= 2 { v["rows"] = json!(a.pos[1..]); } else if !a.all("where").is_empty() { rows_where(&mut v, a); } else { return Err(fail("usage", format!("table {s} needs row ids (r12 …) or --where conditions"))); }
            if s != "move" { "table_duplicate" } else {
                put(&mut v, "before", a.get("before")); put(&mut v, "after", a.get("after"));
                match a.get("to") { Some(w @ ("start" | "end")) => v["to"] = json!(w), Some(n) => v["to"] = json!(n.parse::<u64>().map_err(|_| fail("bad_args", "--to: start, end, or a position (1 is the first)"))?), None => {} }
                "table_move"
            }
        }
        ("table", Some(_)) => {
            with_doc(&mut v, false)?; put(&mut v, "table", a.get("table"));
            if a.pos.len() >= 2 { v["rows"] = json!(a.pos[1..]); } else if !a.all("where").is_empty() { rows_where(&mut v, a); } else { return Err(fail("usage", "table delete needs row ids (r12 …) or --where conditions")); }
            "table_delete"
        }
        ("board", None) => { with_doc(&mut v, false)?; if a.has("full") { v["full"] = json!(true); } "board" }
        ("board", Some("set")) => {
            with_doc(&mut v, false)?;
            if a.pos.len() < 2 { return Err(fail("usage", "omn board set DOC ID… [--x N] [--y N] [--stroke #hex] [--fill #hex|none] [--opacity 0-100] [--link URL|none]")); }
            v["ids"] = json!(a.pos[1..]);
            for k in ["x", "y", "opacity"] { if let Some(n) = a.get(k) { v[k] = json!(n.parse::<f64>().map_err(|_| fail("bad_args", format!("--{k}: a number")))?); } }
            for k in ["stroke", "fill", "link"] { put(&mut v, k, a.get(k)); }
            "board_set"
        }
        ("board", Some(s @ ("duplicate" | "front" | "back" | "forward" | "backward" | "group" | "ungroup" | "align" | "distribute" | "flip" | "lock" | "unlock"))) => {
            let s = s.to_string();
            with_doc(&mut v, false)?;
            let (action, from) = match s.as_str() {
                "align" | "distribute" | "flip" => (format!("{s}-{}", a.nth(1, "a direction")?), 2),
                _ => (s.clone(), 1),
            };
            if a.pos.len() <= from { return Err(fail("usage", format!("omn board {s} DOC{} ID…", if from == 2 { " WAY" } else { "" }))); }
            v["action"] = json!(action);
            v["ids"] = json!(a.pos[from..]);
            "board_act"
        }
        ("board", Some("add")) => {
            with_doc(&mut v, false)?;
            v["elements"] = input.json(a, "elements")?.ok_or_else(|| fail("usage", "board add needs --elements JSON|- (a list of element skeletons)"))?;
            if a.has("replace") { v["replace"] = json!(true); }
            "board_add"
        }
        ("board", Some(_)) => { with_doc(&mut v, false)?; if a.pos.len() < 2 { return Err(fail("usage", "board rm needs element ids")); } v["ids"] = json!(a.pos[1..]); "board_remove" }
        ("new", _) if a.get("template").is_some() => {
            v["template"] = json!(a.get("template")); put(&mut v, "title", a.pos.first().cloned()); put(&mut v, "folder", a.get("in"));
            "template_new"
        }
        ("templates", _) => { put(&mut v, "folder", a.get("in")); "templates" }
        ("template", Some("save")) => { with_doc(&mut v, false)?; "template_save" }
        ("template", _) => return Err(fail("usage", "template save ITEM; `omn templates` lists them, `omn new --template NAME` makes a page from one")),
        ("new", _) => {
            v["title"] = json!(a.nth(0, "a title")?); put(&mut v, "folder", a.get("in")); put(&mut v, "md", input.value(a, "md")?); put(&mut v, "kind", a.get("kind"));
            put(&mut v, "csv", input.value(a, "csv")?); put(&mut v, "fields", a.get("fields").map(|f| f.split(',').map(str::trim).collect::<Vec<_>>()));
            if a.has("markdown") { v["markdown"] = json!(true); }
            put(&mut v, "child_of", a.get("child-of"));
            "create"
        }
        ("mkdir", _) => { v["name"] = json!(a.nth(0, "a folder name")?); put(&mut v, "folder", a.get("in")); "mkdir" }
        ("insert" | "add", _) => {
            with_doc(&mut v, false)?;
            v["ref_is_after"] = json!(a.get("after").is_none() && a.get("end-of").is_none());
            place(&mut v);
            v["md"] = json!(input.value(a, "md")?.ok_or_else(|| fail("usage", "insert needs --md TEXT (or --md - to read stdin)"))?);
            "insert"
        }
        ("replace", _) => { with_doc(&mut v, true)?; v["md"] = json!(input.value(a, "md")?.ok_or_else(|| fail("usage", "replace needs --md TEXT (or --md - to read stdin)"))?); "replace" }
        ("delete", _) => { with_doc(&mut v, true)?; "remove" }
        ("move", _) => { with_doc(&mut v, true)?; place(&mut v); "move" }
        ("set", _) => { with_doc(&mut v, true)?; put(&mut v, "text", input.value(a, "text")?); put(&mut v, "kind", a.get("kind")); put(&mut v, "done", done(a)); put(&mut v, "seq_auto", seq_auto(a)?);
            for k in ["align", "bg", "color", "highlight", "wrap", "nowrap"] { put(&mut v, k, a.get(k)); }
            "set" }
        ("rename", _) => { with_doc(&mut v, false)?; v["title"] = json!(a.nth(1, "the new title")?); "rename" }
        ("mv", _) => {
            let placed = a.get("before").is_some() || a.get("after").is_some() || a.has("start") || a.has("end");
            let (items, folder) = if placed { (&a.pos[..], a.get("in").map(str::to_string)) } else {
                if a.pos.len() < 2 { return Err(fail("usage", "mv needs what to move and a folder: omn mv ITEM… FOLDER").hint("or a place among its siblings: --before/--after ITEM, --start, --end")); }
                (&a.pos[..a.pos.len() - 1], a.pos.last().cloned())
            };
            if items.is_empty() { return Err(fail("usage", "mv needs a document or folder")); }
            if placed && items.len() > 1 { return Err(fail("usage", "--before/--after/--start/--end place one item at a time").hint("move several into a folder with `omn mv A B FOLDER`, then place each")); }
            let calls = items.iter().map(|p| {
                let mut v = json!({ "doc": p, "split": true });
                put(&mut v, "folder", folder.clone()); put(&mut v, "before", a.get("before")); put(&mut v, "after", a.get("after")); put(&mut v, "rev", a.get("expect-rev"));
                put(&mut v, "to", ["start", "end"].into_iter().find(|f| a.has(f)));
                ("mv".to_string(), v)
            }).collect();
            return Ok((calls, true));
        }
        ("rm" | "pin" | "unpin" | "lock" | "unlock", _) => {
            if a.pos.is_empty() { return Err(fail("usage", format!("{cmd} needs a document or folder"))); }
            let op = if cmd == "rm" { "trash" } else { cmd };
            let calls = a.pos.iter().map(|p| { let mut v = json!({ "doc": p, "split": true }); put(&mut v, "rev", a.get("expect-rev")); (op.to_string(), v) }).collect();
            return Ok((calls, true));
        }
        ("duplicate" | "cp", _) => { with_doc(&mut v, false)?; put(&mut v, "title", a.pos.get(1).cloned()); "duplicate" }
        ("call", _) => {
            let op = a.nth(0, "an operation")?.to_string();
            let args: Value = match a.pos.get(1).map(String::as_str) { Some("-") => serde_json::from_str(&input.text()?), Some(s) => serde_json::from_str(s), None => Ok(json!({})) }.map_err(|e| fail("bad_args", format!("JSON: {e}")))?;
            let write = WRITES.contains(&op.as_str());
            return Ok((vec![(op, args)], write));
        }
        ("batch", _) => {
            let text = match a.pos.first().map(String::as_str) { Some("-") | None => input.text()?, Some(s) => s.to_string() };
            let list: Value = serde_json::from_str(&text).map_err(|e| fail("bad_args", format!("JSON: {e}")))?;
            let Some(list) = list.as_array().filter(|l| !l.is_empty()) else { return Err(fail("bad_args", "batch takes a JSON list of {\"op\": NAME, \"args\": {…}}")) };
            let mut calls = vec![];
            for (n, c) in list.iter().enumerate() {
                let op = c.get("op").and_then(Value::as_str).ok_or_else(|| fail("bad_args", format!("item {n}: no \"op\"")))?;
                if matches!(op, "batch" | "run" | "call") { return Err(fail("bad_args", format!("item {n}: {op} does not go inside a batch"))); }
                let args = c.get("args").cloned().unwrap_or_else(|| json!({}));
                if !args.is_object() { return Err(fail("bad_args", format!("item {n}: \"args\" is an object"))); }
                calls.push((op.to_string(), args));
            }
            let write = calls.iter().any(|(op, _)| WRITES.contains(&op.as_str()));
            return Ok((calls, write));
        }
        _ => return Err(fail("usage", format!("unknown command {cmd:?}")).hint("`omn help` lists the commands")),
    };
    Ok((vec![(op.to_string(), v)], WRITES.contains(&op)))
}

pub fn main(mut raw: Vec<String>) -> ! {
    if raw.first().map(String::as_str) == Some("--cli") { raw.remove(0); }
    fdl_core::natural::set_language(&library::app_language());
    let json_out = wants_json(&raw);
    if let Ok(a) = parse(raw.clone())
        && a.pos.first().map(String::as_str) == Some("mcp")
        && !a.has("help")
    {
        std::process::exit(mcp::serve(a.get("library").map(str::to_string)));
    }
    let kind = if raw.first().map(String::as_str) == Some("run") { fdl_core::provenance::ActorKind::Script } else { fdl_core::provenance::ActorKind::Cli };
    fdl_core::provenance::set_actor(fdl_core::provenance::Actor::cli(kind));
    let mut out = String::new();
    let r = execute(raw, Input::stdin(), &mut out);
    print!("{out}");
    if let Err(e) = r {
        if json_out { eprintln!("{}", e.json()); } else { eprintln!("{}", e.text()); }
        std::process::exit(e.exit());
    }
    std::process::exit(0)
}

pub fn execute(raw: Vec<String>, mut input: Input, out: &mut String) -> R<()> {
    let mut a = parse(raw)?;
    if a.pos.is_empty() {
        *out += &if a.has("version") { format!("omn {}\n", env!("CARGO_PKG_VERSION")) } else { format!("{}\n", help::HELP) };
        return Ok(());
    }
    let cmd = a.pos.remove(0);
    if cmd != "set" && (a.has("seq-auto") || a.has("no-seq-auto") || a.get("seq-auto").is_some() || a.get("no-seq-auto").is_some()) {
        return Err(fail("usage", "--seq-auto / --no-seq-auto apply to `omn set` only").hint("omn set DOC#REF --seq-auto turns a heading's numbering on"));
    }
    match cmd.as_str() {
        "help" => { *out += &help::of(a.pos.first().map(String::as_str))?; return Ok(()); }
        "guide" | "skill" if a.pos.first().map(String::as_str) != Some("import") => { *out += GUIDE; return Ok(()); }
        "version" => { *out += &format!("omn {}\n", env!("CARGO_PKG_VERSION")); return Ok(()); }
        _ if a.has("help") => { *out += &help::of(Some(&cmd))?; return Ok(()); }
        "folders" => return app_control::folders(&a, out),
        "sync" => return sync::sync(&a, &mut input, out),
        "export" if a.get("git").is_some() => return history::export_git(&a, out),
        "log" => return history::log(&a, out),
        "show" => return history::show(&a, out),
        "diff" => return history::diff(&a, out),
        "blame" => return history::blame(&a, out),
        "revert" => return history::revert(&a, out),
        "restore" if a.get("at").is_some() => return history::restore_at(&a, out),
        _ => {}
    }
    let json_out = a.has("json");
    let dry = a.has("dry-run");
    let mut s = Session::open(a.get("library"))?;
    if cmd == "open" { return app_control::open(&mut s, &a, out); }
    if cmd == "clip" { return clip::clip(&mut s, &a, &mut input, out); }
    if cmd == "run" {
        let code = match (a.get("code"), a.pos.first().map(String::as_str)) {
            (Some(c), _) => c.to_string(),
            (None, Some("-")) | (None, None) => input.text().map_err(|_| fail("usage", "run needs a script: a file, - (stdin) or -e CODE"))?,
            (None, Some(f)) => std::fs::read_to_string(f).map_err(|e| fail("io", format!("{f}: {e}")))?,
        };
        let timeout = a.get("timeout").and_then(|t| t.parse::<u64>().ok()).unwrap_or(60);
        let (back, r) = js::run(s, &code, timeout, out);
        s = back;
        r?;
        if s.changed() {
            let report = s.commit(dry)?;
            if json_out { *out += &format!("{}\n", json!({ "committed": !dry, "changes": report })); } else { *out += &output::report(&report, dry); }
        }
        return Ok(());
    }
    let (calls, write) = to_calls(&cmd, &mut a, &mut input)?;
    let mut results = vec![];
    let mut step_out = String::new();
    for (op, args) in &calls {
        let v = s.call(op, args)?;
        if !json_out { step_out += &output::text(op, &v); }
        results.push(v);
    }
    let mut v = if results.len() == 1 { results.pop().unwrap() } else { json!(results) };
    if write {
        let report = s.commit(dry)?;
        if json_out {
            if !v.is_object() { v = json!({ "results": v }); }
            v["changes"] = report;
            v["committed"] = json!(!dry);
        } else {
            *out += &step_out;
            *out += &output::report(&report, dry);
        }
    } else if !json_out {
        *out += &step_out;
    }
    if cmd == "new" && a.has("open") && !dry && let Some(path) = v.get("path").and_then(Value::as_str).map(str::to_string) {
        let mut s = Session::open(a.get("library"))?;
        let mut how = parse(vec!["--".to_string(), path])?;
        if json_out {
            how.flags.push("json".into());
            let mut open_out = String::new();
            app_control::open(&mut s, &how, &mut open_out)?;
            if !v.is_object() { v = json!({ "result": v }); }
            if let Ok(parsed) = serde_json::from_str::<Value>(open_out.trim()) {
                v["opened"] = parsed;
            }
            *out += &format!("{v}\n");
        } else {
            app_control::open(&mut s, &how, out)?;
        }
    } else if json_out {
        *out += &format!("{v}\n");
    }
    Ok(())
}
