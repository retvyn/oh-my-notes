use std::path::{Path, PathBuf};

use fdl_core::store::Store;
use serde_json::{Value, json};

use crate::fail::{R, fail};
use crate::session::{Pending, Session, VersionOp, arg, date_ms, diff_lines, flag, need};

const IMPORT_LIMIT: u64 = 32 * 1024 * 1024;

impl Session {
    fn version(&mut self, id: &str, spec: &str) -> R<fdl_core::versions::Version> {
        let list = self.lib_of(id)?.versions(id);
        let s = spec.trim().trim_start_matches('@');
        let hit = match s.parse::<usize>() {
            Ok(n) if n >= 1 && n <= list.len() && s.len() < 6 => list.get(n - 1).cloned(),
            _ => list.iter().find(|v| v.name == s || v.label.as_deref() == Some(s)).cloned(),
        };
        hit.ok_or_else(|| fail("not_found", format!("no version {spec:?} ({} kept)", list.len())).hint("`omn history DOC` lists them; 1 is the newest"))
    }

    pub(crate) fn history(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let id = self.saved_id(i)?;
        let path = self.docs[i].path.clone();
        if let Some(spec) = arg(a, "version") {
            let v = self.version(&id, spec)?;
            let lines = self.lib_of(&id)?.version_diff(&id, &v.name, None).map_err(|e| fail("io", format!("{e:#}")))?;
            return Ok(json!({ "path": path, "version": v.name, "time": date_ms(v.ms), "label": v.label, "diff": diff_lines(&lines) }));
        }
        let store = self.lib_of(&id)?;
        let all = store.versions(&id);
        let list: Vec<Value> = all.iter().enumerate().map(|(n, v)| {
            let newer = n.checked_sub(1).map(|k| all[k].name.as_str());
            let lines = store.version_diff(&id, &v.name, newer).unwrap_or_default();
            let (add, del) = lines.iter().fold((0, 0), |(a, d), l| match l.kind { fdl_core::diff::Kind::Added => (a + 1, d), fdl_core::diff::Kind::Removed => (a, d + 1), _ => (a, d) });
            json!({ "n": n + 1, "version": v.name, "time": date_ms(v.ms), "size": v.size, "label": v.label, "then": format!("+{add} -{del}") })
        }).collect();
        Ok(json!({ "path": path, "versions": list }))
    }

    pub(crate) fn restore(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let id = self.saved_id(i)?;
        let path = self.docs[i].path.clone();
        self.lib_of(&id)?.ensure_unlocked(&id).map_err(|e| crate::fail::from_store(e, Some(&path)))?;
        let v = self.version(&id, need(a, "version")?)?;
        if self.docs[i].kind == "table" {
            self.pending.push(Pending::RestoreTable { id, version: v.name.clone() });
            return Ok(json!({ "path": self.docs[i].path, "restore": v.name, "time": date_ms(v.ms) }));
        }
        let doc = self.lib_of(&id)?.version_document(&id, &v.name).map_err(|e| fail("io", format!("{e:#}")))?;
        let d = &mut self.docs[i];
        if d.doc != doc { d.doc = doc; d.dirty = true; d.keep_version = true; }
        Ok(json!({ "path": d.path, "restore": v.name, "time": date_ms(v.ms) }))
    }

    fn all_trash(&mut self) -> Vec<(String, fdl_core::store::TrashEntry)> {
        self.tops.folders.iter_mut().filter_map(|r| Some((r.key.clone(), r.store.as_mut()?)))
            .flat_map(|(k, s)| s.list_trash().into_iter().map(move |t| (k.clone(), t))).collect()
    }

    pub(crate) fn trash_list(&mut self) -> R<Value> {
        let list: Vec<Value> = self.all_trash().iter().map(|(k, t)| json!({ "id": t.id, "title": t.title, "folder": self.top_name(k), "deleted": date_ms(t.deleted * 1000) })).collect();
        let days = self.tops.folders.iter().find_map(|r| r.store.as_ref()).map_or(fdl_core::store::TRASH_DAYS, |s| s.settings().trash_days());
        Ok(json!({ "days": days, "items": list }))
    }

    pub(crate) fn untrash(&mut self, a: &Value) -> R<Value> {
        let (k, t) = self.trashed(need(a, "name")?)?;
        self.pending.push(Pending::Untrash { top: k.clone(), id: t.id.clone(), title: t.title.clone() });
        Ok(json!({ "title": t.title, "id": t.id, "folder": self.top_name(&k), "untrash": true }))
    }

    fn trashed(&mut self, spec: &str) -> R<(String, fdl_core::store::TrashEntry)> {
        let spec = spec.trim();
        let list = self.all_trash();
        let hits: Vec<_> = list.iter().filter(|(_, t)| t.id == spec || t.title == spec).collect();
        let hits = if hits.is_empty() { list.iter().filter(|(_, t)| t.title.to_lowercase().contains(&spec.to_lowercase())).collect() } else { hits };
        match hits.as_slice() {
            [(k, t)] => Ok((k.clone(), t.clone())),
            [] => Err(fail("not_found", format!("nothing called {spec:?} in the trash")).hint("`omn trash` lists it")),
            many => Err(fail("ambiguous", format!("{} items match {spec:?}: {}", many.len(), many.iter().map(|(k, t)| format!("{} ({}, in {})", t.title, t.id, self.top_name(k))).collect::<Vec<_>>().join(", "))).hint("pass the id")),
        }
    }

    pub(crate) fn trash_purge(&mut self, a: &Value) -> R<Value> {
        let items: Vec<(String, fdl_core::store::TrashEntry)> = if flag(a, "all") { self.all_trash() } else { vec![self.trashed(need(a, "name")?)?] };
        if !flag(a, "force") && !flag(a, "dry_run") {
            return Err(fail("confirm", format!("this deletes {} item(s) for good: {}", items.len(), items.iter().map(|(_, t)| t.title.as_str()).take(10).collect::<Vec<_>>().join(", "))).hint("add --force to delete them, or --dry-run to see what would go"));
        }
        let out: Vec<Value> = items.iter().map(|(k, t)| json!({ "id": t.id, "title": t.title, "folder": self.top_name(k) })).collect();
        for (k, t) in items { self.pending.push(Pending::Purge { top: k, id: t.id, title: t.title }); }
        Ok(json!({ "purge": out }))
    }

    pub(crate) fn settings(&mut self, a: &Value) -> R<Value> {
        let only = match arg(a, "folder") { Some(f) => match self.landing(Some(f))? { (k, None) => Some(k), _ => return Err(fail("usage", "settings belong to a top-level folder")).map_err(|f| f.hint("--in one of the folders `omn ls` lists")) }, None => None };
        let days = a.get("trash_days").and_then(Value::as_u64);
        let retention = match a.get("history_retention_days").filter(|v| !v.is_null()) {
            Some(raw) => Some(raw.as_u64().filter(|&n| n <= u32::MAX as u64).ok_or_else(|| fail("bad_args", "history retention days: 0 (forever) or positive number of days"))? as u32),
            None => None,
        };
        if let Some(d) = days && !(1..=fdl_core::store::TRASH_DAYS).contains(&d) { return Err(fail("bad_args", format!("trash days: 1 to {}", fdl_core::store::TRASH_DAYS))); }
        let keys: Vec<String> = self.tops.folders.iter().filter(|r| r.store.is_some() && only.as_ref().is_none_or(|k| *k == r.key)).map(|r| r.key.clone()).collect();
        let mut list = vec![];
        for k in &keys {
            let st = self.lib(k)?.settings();
            list.push(json!({ "folder": self.top_name(k), "key": k, "trash_days": st.trash_days(), "history_retention_days": st.history_retention_days() }));
            if days.is_some() || retention.is_some() { self.pending.push(Pending::Settings { top: k.clone(), trash_days: days, history_retention_days: retention }); }
        }
        let prefs = read_prefs();
        let quick = prefs.get("quick_note_folder").and_then(Value::as_str).filter(|k| !k.is_empty());
        let quick = self.tops.quick_note_folder(quick.unwrap_or("")).map(|r| r.name());
        let mut set = vec![];
        for kv in a.get("set").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let (k, val) = kv.split_once('=').ok_or_else(|| fail("bad_args", format!("--set {kv}: KEY=VALUE")).hint(editing_keys()))?;
            let pref = EDITING.iter().find(|p| p.key == k.trim()).ok_or_else(|| fail("bad_args", format!("no setting {:?}", k.trim())).hint(editing_keys()))?;
            let to = pref.values.iter().find(|(name, _)| *name == val.trim()).ok_or_else(|| fail("bad_args", format!("{}: {}", pref.key, pref.values.iter().map(|v| v.0).collect::<Vec<_>>().join(" | "))))?;
            set.push((pref.field, serde_json::from_str::<Value>(to.1).unwrap()));
        }
        let shown = |list: &[EditPref]| {
            let mut m = serde_json::Map::new();
            for p in list {
                let now = set.iter().rev().find(|(f, _)| *f == p.field).map(|(_, v)| v.clone()).or_else(|| prefs.get(p.field).cloned()).unwrap_or_else(|| serde_json::from_str(p.default).unwrap());
                let name = p.values.iter().find(|(_, j)| serde_json::from_str::<Value>(j).ok().as_ref() == Some(&now)).map(|v| json!(v.0)).unwrap_or(now);
                m.insert(p.key.into(), name);
            }
            m
        };
        let editing = shown(EDITING);
        if !set.is_empty() { self.pending.push(Pending::Prefs(set)); }
        Ok(json!({ "folders": list, "quick_note_folder": quick, "editing": editing }))
    }

    pub(crate) fn version_op(&mut self, op: &str, a: &Value) -> R<Value> {
        if op == "version_delete" {
            return Err(fail("unsupported", "deleting document version history is not supported to ensure rollback safety")
                .hint("configure retention duration with `omn settings --history-retention-days DAYS` (0 = forever)"));
        }
        let i = self.doc_arg(a)?;
        let id = self.saved_id(i)?;
        let (path, title) = (self.docs[i].path.clone(), self.docs[i].title.clone());
        if op == "version_save" || op == "version_label" {
            self.lib_of(&id)?.ensure_unlocked(&id).map_err(|e| crate::fail::from_store(e, Some(&path)))?;
        }
        if op == "version_save" {
            if self.docs[i].dirty { return Err(fail("bad_args", "save the edits of this run first: a version keeps the file as it is on disk")); }
            self.pending.push(Pending::Version { id, what: VersionOp::Save(arg(a, "label").map(str::to_string)) });
            return Ok(json!({ "path": path, "save_version": true }));
        }
        let v = self.version(&id, need(a, "version")?)?;
        let what = match op {
            "version_label" => VersionOp::Label(v.name.clone(), arg(a, "label").map(str::trim).filter(|l| !l.is_empty()).map(str::to_string)),
            _ => {
                let tag = v.label.clone().unwrap_or_else(|| date_ms(v.ms).rsplit(' ').next().unwrap_or_default().to_string());
                VersionOp::Copy(v.name.clone(), arg(a, "title").map(str::to_string).unwrap_or_else(|| format!("{title}（{tag}）")))
            }
        };
        let mut out = json!({ "path": path, "version": v.name, "time": date_ms(v.ms) });
        match &what { VersionOp::Label(_, l) => out["label"] = json!(l), VersionOp::Copy(_, t) => out["copy"] = json!(t), VersionOp::Save(_) => {} }
        self.pending.push(Pending::Version { id, what });
        Ok(out)
    }

    pub(crate) fn assets_clean(&mut self, a: &Value) -> R<Value> {
        let unused = self.unused_assets()?;
        let want: Option<Vec<&str>> = match a.get("names") { Some(Value::Array(l)) => Some(l.iter().filter_map(Value::as_str).collect()), _ => None };
        if let Some(w) = &want && let Some(n) = w.iter().find(|n| !unused.iter().any(|(_, x, _)| x == **n)) { return Err(fail("not_found", format!("{n:?} is not an unused asset")).hint("`omn check` lists the unused ones")); }
        let mut out = vec![];
        let mut by_top: Vec<(String, Vec<String>)> = vec![];
        for (k, name, size) in unused.into_iter().filter(|(_, n, _)| want.as_ref().is_none_or(|w| w.contains(&n.as_str()))) {
            out.push(json!({ "path": self.full_path(&k, &format!("{}/{name}", fdl_core::store::ASSETS)), "size": size }));
            match by_top.iter_mut().find(|(t, _)| *t == k) { Some((_, l)) => l.push(name), None => by_top.push((k, vec![name])) }
        }
        for (top, names) in by_top { self.pending.push(Pending::CleanAssets { top, names }); }
        Ok(json!({ "unused": out }))
    }

    pub(crate) fn import(&mut self, a: &Value) -> R<Value> {
        if self.sandbox { return Err(fail("sandbox", "a script cannot read files outside the library").hint("run `omn import FILE` from the shell")); }
        let path = std::path::absolute(need(a, "path")?).map_err(|e| fail("bad_args", e.to_string()))?;
        if !path.exists() { return Err(fail("not_found", format!("no file or folder {}", path.display()))); }
        let how = if fdl_core::siyuan::recognizes(&path) { "siyuan" } else if path.is_dir() { "folder" } else { kind_of_file(&path)?; "file" };
        if how == "folder" && scan(&path, 0).is_none_or(|t| t.files == 0) { return Err(fail("not_found", format!("no Markdown or DocxXML files in {}", path.display()))); }
        let (top, folder) = self.landing(arg(a, "folder"))?;
        let to = self.folder_rel(folder.as_deref());
        let shown = self.full_path(&top, &to);
        self.pending.push(Pending::Import { top, path: path.clone(), folder: Some(to).filter(|t| !t.is_empty()) });
        Ok(json!({ "path": path.display().to_string(), "import": how, "to": shown }))
    }
}

pub(crate) fn import_any(store: &mut Store, top: &Path, path: &Path, parent: Option<&str>) -> R<(String, Value)> {
    if fdl_core::siyuan::recognizes(path) {
        let src = fdl_core::siyuan::open(path).map_err(|e| fail("parse", format!("{}: {e:#}", path.display())))?;
        let zh = app_language_is_chinese();
        let tr = |z: &str, e: &str| if zh { z.to_string() } else { e.to_string() };
        let labels = fdl_core::siyuan::Labels { attributes: tr("思源笔记属性", "SiYuan attributes"), block: tr("块", "Block"), name: tr("属性", "Attribute"), value: tr("值", "Value"),
            document: tr("文档", "Document"), query: tr("思源笔记嵌入块（查询结果没有导入）：", "SiYuan embed (its query results were not imported):"),
            note: tr("文档", "Document"), end: tr("（结束）", " (end)"), links: tr("（链接）", " (links)") };
        let io = |e: anyhow::Error| fail("io", format!("{}: {e:#}", path.display()));
        let wrap = if src.notebooks.len() > 1 {
            let id = store.create_folder(&tr("思源笔记", "SiYuan"), parent).map_err(io)?;
            if parent.is_some() { let _ = store.set_parent(&id, parent); }
            Some(id)
        } else { None };
        let r = fdl_core::siyuan::import(store, &src, wrap.as_deref().or(parent), &labels, &mut fdl_core::siyuan::DataTables).map_err(io)?;
        let id = wrap.or_else(|| r.folders.first().cloned()).ok_or_else(|| fail("not_found", format!("no notebook in {}", path.display())))?;
        let refs = |l: &[fdl_core::siyuan::Ref]| l.iter().map(|x| json!({ "doc": x.doc, "text": x.text })).collect::<Vec<_>>();
        let report = json!({ "notebooks": r.notebooks, "documents": r.docs, "failed": r.failed, "degraded": r.degraded, "block_refs": refs(&r.block_refs), "broken_refs": refs(&r.broken_refs),
            "embeds": r.embeds, "queries": r.queries, "databases": r.databases,
            "tables": r.tables.iter().map(|(id, names)| json!({ "id": id, "tables": names })).collect::<Vec<_>>(), "table_losses": r.table_losses, "missing_assets": r.missing_assets, "attributes": r.attributes, "flashcards": r.flashcards });
        return Ok((id, json!({ "siyuan": report })));
    }
    if path.is_dir() {
        let t = scan(path, 0).ok_or_else(|| fail("not_found", format!("no folder {}", path.display())))?;
        let mut failed = vec![];
        let id = import_tree(store, top, &t, &t.dir, parent, &mut failed).ok_or_else(|| fail("io", format!("{}: {}", path.display(), failed.first().cloned().unwrap_or_default())))?;
        return Ok((id, json!({ "documents": t.files - failed.len(), "failed": failed })));
    }
    let id = import_file(store, top, path, parent, None)?;
    keep_times(store, &id, path);
    Ok((id, json!({})))
}

pub(crate) struct Scanned { name: String, dir: PathBuf, dirs: Vec<Scanned>, docs: Vec<PathBuf>, files: usize }

fn scan(dir: &Path, depth: usize) -> Option<Scanned> {
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let mut t = Scanned { name, dir: dir.to_path_buf(), dirs: vec![], docs: vec![], files: 0 };
    if depth > 32 { return Some(t); }
    let mut items: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    items.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in items {
        let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
        let Ok(ft) = e.file_type() else { continue };
        if n.starts_with('.') || ft.is_symlink() { continue; }
        if ft.is_dir() {
            if matches!(n.as_str(), "node_modules" | "target") { continue; }
            if let Some(sub) = scan(&p, depth + 1) && sub.files > 0 { t.files += sub.files; t.dirs.push(sub); }
        } else if matches!(kind_of_file(&p), Ok(FileKind::Markdown | FileKind::DocxXml)) && p.extension().is_some_and(|x| !x.eq_ignore_ascii_case("txt")) {
            t.docs.push(p);
            t.files += 1;
        }
        if t.files > IMPORT_FOLDER_LIMIT { break; }
    }
    Some(t)
}

const IMPORT_FOLDER_LIMIT: usize = 20_000;

fn import_tree(store: &mut Store, top: &Path, t: &Scanned, root: &Path, parent: Option<&str>, failed: &mut Vec<String>) -> Option<String> {
    let id = match store.create_folder(&t.name, parent) {
        Ok(id) => id,
        Err(e) => { failed.push(format!("{}: {e:#}", t.dir.display())); return None; }
    };
    if parent.is_some() { let _ = store.set_parent(&id, parent); }
    let first = t.docs.iter().filter_map(|p| fdl_core::vfs::file_times(p).map(|(m, _)| m)).min();
    if let Some(made) = fdl_core::vfs::made_time(&t.dir).or(first) { let _ = store.update_meta(&id, |m| m.created = made); }
    for sub in &t.dirs { import_tree(store, top, sub, root, Some(&id), failed); }
    for p in &t.docs {
        match import_file(store, top, p, Some(&id), Some(root)) {
            Ok(doc) => keep_times(store, &doc, p),
            Err(e) => failed.push(format!("{}: {}", p.display(), e.message)),
        }
    }
    Some(id)
}

fn keep_times(store: &mut Store, id: &str, src: &Path) {
    let md = matches!(kind_of_file(src), Ok(FileKind::Markdown));
    let mut front = if store.is_markdown(id) { fdl_core::markdown::front_matter_times(&store.front_matter_of(id)) } else { (None, None) };
    if front == (None, None) && md { front = fdl_core::store::read_bounded(src, IMPORT_LIMIT).map(|b| fdl_core::siyuan::markdown_times(&String::from_utf8_lossy(&b))).unwrap_or_default(); }
    let file = fdl_core::vfs::file_times(src);
    if file.is_none() && front == (None, None) { return; }
    let now = fdl_core::time::now();
    let (file_made, file_changed) = file.unwrap_or((now, now));
    let changed = front.1.unwrap_or(file_changed);
    let made = front.0.unwrap_or(file_made.min(changed));
    let changed = changed.max(made);
    if let Some(p) = store.file_path(id) { let _ = fdl_core::vfs::set_modified(&p, changed); }
    let _ = store.update_meta(id, |m| { m.created = made; m.modified = changed; });
}

impl Session {
    pub(crate) fn guide_import(&mut self, a: &Value) -> R<Value> {
        let top = match arg(a, "folder") {
            Some(spec) => match self.landing(Some(spec))? {
                (top, None) => top,
                _ => return Err(fail("usage", "the guide goes to the top of a top-level folder")).map_err(|f| f.hint("pass one of the folders `omn ls` lists, e.g. --in \"Oh My Notes\"")),
            },
            None => { let home = Store::legacy_dir(); match self.tops.folders.iter().find(|r| r.store.is_some() && r.path == home) { Some(r) => r.key.clone(), None => self.landing(None)?.0 } }
        };
        let chinese = match arg(a, "lang") {
            Some("zh") => true,
            Some("en") => false,
            Some(l) => return Err(fail("usage", format!("no guide in {l:?}")).hint("--lang zh or --lang en")),
            None => app_language_is_chinese(),
        };
        let name = fdl_core::guides::folder_name(chinese);
        self.pending.push(Pending::ImportGuides { top: top.clone(), chinese });
        Ok(json!({ "path": self.full_path(&top, name), "guide": if chinese { "zh" } else { "en" } }))
    }
}

fn app_language_is_chinese() -> bool { app_language() == "zh" }

pub(crate) fn app_language() -> String {
    let prefs = [Store::settings_dir(), Store::legacy_dir().join(".ohmynote")].map(|d| d.join("preferences.json"));
    let Some(p) = prefs.iter().find_map(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return "en".into() };
    match p.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()) {
        Some(l) => l.to_string(),
        None => if p.get("english").and_then(Value::as_bool) == Some(false) { "zh".into() } else { "en".into() },
    }
}

enum FileKind { Markdown, DocxXml, Csv, Board }

fn kind_of_file(p: &Path) -> R<FileKind> {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Ok(match ext.as_str() {
        "md" | "markdown" | "mark" | "txt" => FileKind::Markdown,
        "xml" => FileKind::DocxXml,
        "csv" | "tsv" => FileKind::Csv,
        "excalidraw" => FileKind::Board,
        _ => return Err(fail("unsupported", format!("cannot import .{ext} files")).hint("Markdown (.md, .txt), DocxXML (.xml), CSV/TSV and .excalidraw are imported")),
    })
}

pub(crate) fn import_file(store: &mut Store, top: &Path, path: &Path, parent: Option<&str>, root: Option<&Path>) -> R<String> {
    let bytes = fdl_core::store::read_bounded(path, IMPORT_LIMIT)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().trim().to_string();
    let made = match kind_of_file(path)? {
        FileKind::Markdown => {
            let siyuan = fdl_core::siyuan::markdown_text(text);
            let text = siyuan.as_deref().unwrap_or(text);
            let mut doc = fdl_core::markdown::parse_file(text, &stem, path.parent());
            if let Some(dir) = path.parent() { fdl_core::markdown::wiki_images(&mut doc.blocks, dir, root); }
            let assets = Store::assets_in(top);
            let mut failed = None;
            crate::blocks::each_block(&mut doc.blocks, &mut |b| {
                let fdl_core::model::BlockKind::Image { src, .. } = &mut b.kind else { return };
                let Some((from, to)) = picture_copy(top, &assets, src) else { return };
                match copy_picture_if_needed(&from, &to) {
                    Ok(_) => *src = to.to_string_lossy().into_owned(),
                    Err(e) => { failed.get_or_insert(format!("{}: {e}", from.display())); }
                }
            });
            if let Some(e) = failed { return Err(fail("io", e)); }
            store.create_markdown_in(&doc, fdl_core::markdown::front_matter(text).0, parent)
        }
        FileKind::DocxXml => store.import_into(path, parent),
        FileKind::Csv => {
            let mut base = fdl_core::table::Base::default();
            let t = fdl_core::table::csv::import(&mut base, &stem, text);
            base.tables.push(t);
            store.create_table_in(&stem, &base, parent)
        }
        FileKind::Board => {
            let board = fdl_core::whiteboard::Board::from_file(text).map_err(|e| fail("parse", format!("{}: {e:#}", path.display())))?;
            store.create_board_in(&stem, &board, parent)
        }
    };
    made.map_err(|e| fail("io", format!("{}: {e:#}", path.display())))
}

pub(crate) fn picture_copy(top: &Path, assets: &Path, src: &str) -> Option<(PathBuf, PathBuf)> {
    let from = PathBuf::from(fdl_core::markdown::percent_decode(src.strip_prefix("file://").unwrap_or(src)));
    if !from.is_absolute() || from.starts_with(top) { return None; }
    let ext = from.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !["jpeg", "jpg", "png", "gif", "webp", "bmp"].contains(&ext.as_str()) || !from.is_file() { return None; }
    let bytes = fdl_core::store::read_bounded(&from, IMPORT_LIMIT).ok()?;
    let stem: String = from.file_stem().and_then(|s| s.to_str()).unwrap_or("image").chars().map(|c| if matches!(c, '/' | '\\' | ':') || c.is_control() { '_' } else { c }).take(80).collect();
    let stem = stem.trim().trim_start_matches('.');
    let digest = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
    let mut tag = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut tag, "{b:02x}");
    }
    Some((from, assets.join(format!("{tag}-{}.{ext}", if stem.is_empty() { "image" } else { stem }))))
}

pub(crate) fn picture_matches(from: &Path, to: &Path) -> bool {
    let (Ok(fm), Ok(tm)) = (std::fs::metadata(from), std::fs::metadata(to)) else { return false };
    if !tm.is_file() || fm.len() != tm.len() {
        return false;
    }
    match (fdl_core::store::read_bounded(from, IMPORT_LIMIT), fdl_core::store::read_bounded(to, IMPORT_LIMIT)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub(crate) fn copy_picture_if_needed(from: &Path, to: &Path) -> std::io::Result<bool> {
    if picture_matches(from, to) {
        return Ok(false);
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(from, to)?;
    Ok(true)
}

pub(crate) struct EditPref { pub key: &'static str, field: &'static str, values: &'static [(&'static str, &'static str)], default: &'static str }

const ON_OFF: &[(&str, &str)] = &[("on", "true"), ("off", "false")];
const fn switch(key: &'static str, field: &'static str, default: &'static str) -> EditPref { EditPref { key, field, values: ON_OFF, default } }

pub(crate) const EDITING: &[EditPref] = &[
    switch("backspace_to_title", "backspace_to_title", "true"),
    switch("cjk_spacing", "cjk_spacing", "false"),
    switch("markdown_shortcuts", "md_shortcuts", "true"),
    switch("auto_pair", "auto_pair", "false"),
    switch("smart_punctuation", "smart_punct", "false"),
    switch("calculate", "calc", "false"),
    EditPref { key: "insert_menu", field: "insert_menu", values: &[("list", "\"\""), ("tiles", "\"tiles\"")], default: "\"\"" },
    switch("vim", "vim", "false"),
    switch("vim_switch_input", "vim_ime", "true"),
    EditPref { key: "quick_new", field: "new_default", values: &[("last", "\"\""), ("document", "\"doc\""), ("markdown", "\"markdown\"")], default: "\"\"" },
    switch("code_wrap", "code_wrap", "false"),
    EditPref { key: "code_indent", field: "code_indent", values: &[("4", "\"\""), ("2", "\"2\""), ("tab", "\"tab\"")], default: "\"\"" },
    EditPref { key: "paste", field: "paste_plain", values: &[("formatting", "false"), ("text", "true")], default: "false" },
    switch("smooth_caret", "smooth_caret", "false"),
    switch("page_numbers", "page_numbers", "false"),
    switch("typewriter", "typewriter", "false"),
    switch("paragraph_focus", "paragraph_focus", "false"),
    EditPref { key: "image_width", field: "image_width", values: &[("original", "\"\""), ("25", "\"25\""), ("50", "\"half\""), ("75", "\"75\""), ("100", "\"fit\"")], default: "\"\"" },
    EditPref { key: "image_align", field: "image_align", values: &[("center", "\"\""), ("left", "\"left\"")], default: "\"\"" },
    EditPref { key: "comments_pane", field: "comment_pane", values: &[("always", "\"\""), ("when_needed", "\"demand\"")], default: "\"\"" },
    switch("spell_check", "check_spelling", "false"),
    switch("grammar_check", "grammar_check", "false"),
];

fn editing_keys() -> String {
    format!("settings: {}", EDITING.iter().map(|p| format!("{}={}", p.key, p.values.iter().map(|v| v.0).collect::<Vec<_>>().join("|"))).collect::<Vec<_>>().join(", "))
}

fn prefs_path() -> std::path::PathBuf { fdl_core::store::Store::settings_dir().join("preferences.json") }

fn try_read_prefs() -> anyhow::Result<serde_json::Map<String, Value>> {
    let path = prefs_path();
    match std::fs::read(&path) {
        Ok(b) => {
            let v: Value = serde_json::from_slice(&b)
                .map_err(|e| anyhow::anyhow!("preferences.json is corrupted ({}): {e}", path.display()))?;
            v.as_object()
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("preferences.json root is not a JSON object"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Map::new()),
        Err(e) => Err(anyhow::anyhow!("failed to read {}: {e}", path.display())),
    }
}

fn read_prefs() -> serde_json::Map<String, Value> {
    try_read_prefs().unwrap_or_default()
}

fn apply_pref_updates(p: &mut serde_json::Map<String, Value>, set: &[(&'static str, Value)]) {
    for (k, v) in set {
        p.insert(k.to_string(), v.clone());
        if *k == "code_wrap" {
            p.remove("last_code_wrap");
        }
    }
}

pub(crate) fn write_prefs(set: &[(&'static str, Value)]) -> anyhow::Result<()> {
    let mut p = try_read_prefs()?;
    apply_pref_updates(&mut p, set);
    let path = prefs_path();
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let tmp = path.with_extension("json.cli-tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(p))?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{apply_pref_updates, copy_picture_if_needed, picture_copy};
    use serde_json::{Map, Value};

    #[test]
    fn setting_code_wrap_clears_last_code_wrap_override() {
        let mut prefs = Map::new();
        prefs.insert("code_wrap".into(), Value::Bool(false));
        prefs.insert("last_code_wrap".into(), Value::Bool(false));
        apply_pref_updates(&mut prefs, &[("code_wrap", Value::Bool(true))]);
        assert_eq!(prefs.get("code_wrap"), Some(&Value::Bool(true)));
        assert!(!prefs.contains_key("last_code_wrap"));

        prefs.insert("last_code_wrap".into(), Value::Bool(true));
        apply_pref_updates(&mut prefs, &[("vim", Value::Bool(true))]);
        assert_eq!(prefs.get("last_code_wrap"), Some(&Value::Bool(true)));
    }

    #[test]
    fn picture_copy_hashes_content_and_skips_matching_dest() {
        let tmp = fdl_core::vfs::TestDir::new("omn-cli-pic-copy");
        let top = tmp.join("lib");
        let assets = top.join(".assets");
        let outside = tmp.join("outside");
        std::fs::create_dir_all(&top).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let img = outside.join("diagram.png");
        let payload = b"\x89PNG\r\n\x1a\npayload-v1";
        std::fs::write(&img, payload).unwrap();

        let (from1, to1) = picture_copy(&top, &assets, img.to_str().unwrap()).unwrap();
        let (from2, to2) = picture_copy(&top, &assets, img.to_str().unwrap()).unwrap();
        assert_eq!(from1, img);
        assert_eq!(from2, img);
        assert_eq!(to1, to2);
        let name = to1.file_name().unwrap().to_str().unwrap();
        let prefix = name.split('-').next().unwrap();
        assert_eq!(prefix.len(), 16);
        assert!(prefix.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(name.ends_with("-diagram.png"));

        assert!(copy_picture_if_needed(&from1, &to1).unwrap());
        assert!(!copy_picture_if_needed(&from2, &to2).unwrap());
        assert_eq!(std::fs::read_dir(&assets).unwrap().count(), 1);

        std::fs::write(&to1, b"truncated").unwrap();
        assert!(copy_picture_if_needed(&from1, &to1).unwrap());
        assert_eq!(std::fs::read(&to1).unwrap(), payload);

        std::fs::write(&img, b"\x89PNG\r\n\x1a\npayload-v2").unwrap();
        let (_, to3) = picture_copy(&top, &assets, img.to_str().unwrap()).unwrap();
        assert_ne!(to3, to1);
    }
}
