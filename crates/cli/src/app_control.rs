use std::path::{Path, PathBuf};

use fdl_core::app_url::Target;
use fdl_core::top_folders::{AddError, RenameError, TopFolders, TopFolder};
use fdl_core::shown::Survey;
use fdl_core::store::INTERNAL;
use serde_json::{Value, json};

use crate::fail::{R, fail};
use crate::session::{Session, arg};
use crate::{Args, blocks};

fn canonical(p: &Path) -> PathBuf { fdl_core::top_folders::plain(p.canonicalize().unwrap_or_else(|_| p.to_path_buf())) }

fn top_folders(writing: bool) -> R<TopFolders> {
    let (entries, fixed) = TopFolders::entries();
    if fixed && writing {
        return Err(fail("fixed", "this run's folder list is fixed (OH_MY_NOTES_HOME is set)").hint("unset OH_MY_NOTES_HOME to change the folders Oh My Notes lists on this computer"));
    }
    Ok(TopFolders::open_with(entries, fixed, crate::session::open_top))
}

fn folder_json(r: &TopFolder, default: bool) -> Value {
    json!({ "name": r.name(), "path": r.path, "key": r.key, "default": default, "available": r.error.is_none(), "error": r.error })
}

pub fn folders(a: &Args, out: &mut String) -> R<()> {
    let json_out = a.has("json");
    let mut pos = a.pos.iter().map(String::as_str);
    match pos.next() {
        None | Some("ls" | "list") => {
            let tops = top_folders(false)?;
            let first = tops.first().map(|r| r.key.clone());
            let list: Vec<Value> = tops.folders.iter().map(|r| folder_json(r, first.as_deref() == Some(&r.key))).collect();
            if json_out { *out += &format!("{}\n", json!({ "folders": list })); return Ok(()); }
            if list.is_empty() { *out += "no folders yet: `omn folders add PATH` adds one\n"; }
            for r in &tops.folders {
                let mut line = format!("{}\t{}\tkey {}", r.name(), r.path.display(), r.key);
                if first.as_deref() == Some(&r.key) { line += "\tdefault"; }
                if let Some(e) = &r.error { line += &format!("\tunavailable: {e}"); }
                *out += &format!("{line}\n");
            }
            Ok(())
        }
        Some("add") => {
            let raw = pos.next().ok_or_else(|| fail("usage", "folders add needs a folder: omn folders add PATH"))?;
            let dir = std::path::absolute(raw).map_err(|e| fail("bad_args", format!("{raw}: {e}")))?;
            if !dir.is_dir() { return Err(fail("not_found", format!("{} is not a folder", dir.display())).hint("make it first (mkdir), or check the path")); }
            let mut tops = top_folders(true)?;
            let name = |tops: &TopFolders, k: &str| tops.folder(k).map(|r| format!("{} ({})", r.name(), r.path.display())).unwrap_or_default();
            match tops.check(&dir) {
                Ok(_) => {}
                Err(AddError::Open(k)) => return Err(fail("already_open", format!("{} is already open", name(&tops, &k))).hint("`omn folders` lists what is open")),
                Err(AddError::TooBroad) => return Err(fail("too_broad", format!("{} is a disk's top or the home folder", dir.display())).hint("add Documents, Desktop and other folders one at a time")),
                Err(AddError::System) => return Err(fail("too_broad", format!("{} is a system folder", dir.display())).hint("add the folder your notes are in, e.g. ~/Documents/Notes")),
                Err(AddError::Other(e)) => return Err(fail("io", e)),
            }
            if !dir.join(INTERNAL).exists() && !a.has("force") {
                let why = match fdl_core::shown::survey(&dir) { Survey::Plain => None, Survey::Big => Some("holds a great many files") };
                if let Some(why) = why {
                    return Err(fail("confirm", format!("{} {why}; Oh My Notes shows only its Markdown and Oh My Notes documents, skips dependencies, build output and what .gitignore ignores, and adds a hidden .ohmynote folder", dir.display())).hint("add --force to add it anyway"));
                }
            }
            if a.has("dry-run") {
                *out += &if json_out { format!("{}\n", json!({ "path": dir, "added": false, "dry_run": true })) } else { format!("would add {} (dry run: nothing written)\n", dir.display()) };
                return Ok(());
            }
            let key = tops.add(&dir).map_err(|e| fail("io", e.to_string()))?;
            let r = tops.folder(&key).unwrap();
            let first = tops.first().is_some_and(|f| f.key == key);
            *out += &if json_out { format!("{}\n", json!({ "added": folder_json(r, first) })) } else { format!("added {}\t{}\tkey {key}\n(used where it is, not copied; Oh My Notes shows it in the sidebar)\n", r.name(), r.path.display()) };
            Ok(())
        }
        Some("remove" | "rm") => {
            let spec = pos.next().ok_or_else(|| fail("usage", "folders remove needs a folder: its name, path or key (`omn folders`)"))?;
            let mut tops = top_folders(true)?;
            let r = one(&tops, spec)?;
            if a.has("dry-run") {
                *out += &if json_out { format!("{}\n", json!({ "key": r.0, "removed": false, "dry_run": true })) } else { format!("would remove {} from the sidebar (dry run: nothing written)\n", r.1) };
                return Ok(());
            }
            tops.remove(&r.0).map_err(|e| fail("io", format!("{e:#}")))?;
            *out += &if json_out { format!("{}\n", json!({ "removed": { "name": r.1, "path": r.2, "key": r.0 } })) } else { format!("removed {} from the sidebar; its files stay in {}\n", r.1, r.2.display()) };
            Ok(())
        }
        Some("rename") => {
            let (spec, name) = (pos.next(), pos.next());
            let (Some(spec), Some(name)) = (spec, name) else { return Err(fail("usage", "omn folders rename NAME|PATH|KEY NEW")) };
            let mut tops = top_folders(true)?;
            let r = one(&tops, spec)?;
            if a.has("dry-run") {
                let to = r.2.with_file_name(fdl_core::store::file_name_for(name.trim()));
                *out += &if json_out { format!("{}\n", json!({ "key": r.0, "path": to, "renamed": false, "dry_run": true })) } else { format!("would rename {} to {} (dry run: nothing written)\n", r.1, to.display()) };
                return Ok(());
            }
            let to = tops.rename(&r.0, name).map_err(|e| match e {
                RenameError::Taken(n) => fail("exists", format!("something called {n:?} is already beside it")),
                RenameError::Empty => fail("bad_args", "a folder's name cannot be empty"),
                RenameError::Denied => fail("io", format!("no permission to rename {}", r.2.display())),
                RenameError::Unavailable => fail("unavailable", format!("{} cannot be opened", r.2.display())),
                RenameError::Fixed => fail("fixed", format!("{} keeps its name: the system names it, or this run was started on it", r.2.display())),
                RenameError::Other(e) => fail("io", e),
            })?;
            let now = tops.folder(&r.0).map(|f| f.name()).unwrap_or_default();
            *out += &if json_out { format!("{}\n", json!({ "renamed": { "key": r.0, "name": now, "path": to, "from": r.2 } })) } else { format!("renamed {} → {now}\t{}\n", r.1, to.display()) };
            Ok(())
        }
        Some("order") => {
            let specs: Vec<&str> = pos.collect();
            if specs.is_empty() { return Err(fail("usage", "omn folders order NAME|KEY… (the ones named come first, in that order)")); }
            let mut tops = top_folders(true)?;
            let mut keys = vec![];
            for s in specs { let k = one(&tops, s)?.0; if !keys.contains(&k) { keys.push(k); } }
            let mut all: Vec<String> = keys.clone();
            all.extend(tops.folders.iter().map(|r| r.key.clone()).filter(|k| !keys.contains(k)));
            if !a.has("dry-run") { tops.arrange(&all).map_err(|e| fail("io", format!("{e:#}")))?; }
            let names: Vec<String> = all.iter().filter_map(|k| tops.folder(k).map(|r| r.name())).collect();
            *out += &if json_out { format!("{}\n", json!({ "order": all.iter().zip(&names).map(|(k, n)| json!({ "key": k, "name": n })).collect::<Vec<_>>(), "dry_run": a.has("dry-run") })) } else { format!("{}{}\n", if a.has("dry-run") { "would order: " } else { "order: " }, names.join(", ")) };
            Ok(())
        }
        Some(x) => Err(fail("usage", format!("unknown folders command {x:?}")).hint("omn folders [add PATH | remove F | rename F NEW | order F…]")),
    }
}

fn one(tops: &TopFolders, spec: &str) -> R<(String, String, PathBuf)> {
    let path = std::path::absolute(spec).ok().filter(|p| p.exists()).map(|p| canonical(&p));
    let mut hits: Vec<&TopFolder> = tops.folders.iter().filter(|r| r.key == spec || path.as_ref().is_some_and(|p| *p == canonical(&r.path))).collect();
    if hits.is_empty() { hits = tops.folders.iter().filter(|r| r.name().to_lowercase() == spec.trim_end_matches(['/', '\\']).to_lowercase()).collect(); }
    match hits.as_slice() {
        [r] => Ok((r.key.clone(), r.name(), r.path.clone())),
        [] => Err(fail("not_found", format!("no top-level folder {spec:?}")).hint("`omn folders` lists them with their paths and keys")),
        many => Err(fail("ambiguous", format!("{} folders are called {spec:?}: {}", many.len(), many.iter().map(|r| format!("{} (key {})", r.path.display(), r.key)).collect::<Vec<_>>().join(", "))).hint("pass its path or key instead")),
    }
}

fn app_key(s: &Session, key: &str) -> R<String> {
    if !s.alone { return Ok(key.to_string()); }
    let dir = canonical(&s.top_dir(key));
    TopFolders::entries().0.into_iter().find(|e| canonical(&e.path) == dir).map(|e| e.key)
        .ok_or_else(|| fail("not_open", format!("{} is not open in Oh My Notes", dir.display())).hint(format!("`omn folders add {}` adds it to the sidebar", dir.display())))
}

pub fn open(s: &mut Session, a: &Args, out: &mut String) -> R<()> {
    let (target, shown) = match (a.get("folder"), a.pos.first()) {
        _ if a.has("trash") => { if a.get("folder").is_some() || !a.pos.is_empty() { return Err(fail("usage", "omn open --trash takes nothing else")); } (Target::Trash, "the trash".to_string()) }
        (Some(f), None) => folder_target(s, f)?,
        (None, Some(spec)) => match doc_target(s, spec) {
            Err(e) if matches!(e.code.as_ref(), "not_found" | "not_a_document") && !spec.contains('#') => folder_target(s, spec).map_err(|_| e)?,
            r => r?,
        },
        (Some(_), Some(_)) => return Err(fail("usage", "omn open DOC[#REF], or omn open --folder FOLDER, not both")),
        (None, None) => return Err(fail("usage", "missing a document: omn open DOC[#REF], --folder FOLDER or --trash")),
    };
    let url = target.to_url();
    let launched = !a.has("dry-run");
    if launched { launch(&url)?; }
    *out += &if a.has("json") { format!("{}\n", json!({ "open": shown, "url": url, "launched": launched })) }
        else { format!("{} {shown} in Oh My Notes\n{url}\n", if launched { "opening" } else { "would open" }) };
    Ok(())
}

fn doc_target(s: &mut Session, spec: &str) -> R<(Target, String)> {
    let a = s.split_doc(&json!({ "doc": spec }))?;
    let i = s.doc_arg(&a)?;
    let d = &s.docs[i];
    let id = d.id.clone().ok_or_else(|| fail("not_found", "not saved yet"))?;
    let block = match arg(&a, "at") {
        Some(at) => Some(blocks::pin_of(&d.doc, blocks::resolve(&d.doc, at)?).ok_or_else(|| fail("bad_ref", format!("no block {at}")))?),
        None => None,
    };
    let shown = match &block { Some(b) => format!("{}{b}", d.path), None => d.path.clone() };
    Ok((Target::Doc { top: Some(app_key(s, &d.top.clone())?), doc: id, block, comment: None, element: None }, shown))
}

fn folder_target(s: &Session, spec: &str) -> R<(Target, String)> {
    let (key, folder) = s.locate(Some(spec))?.ok_or_else(|| fail("usage", "主页 itself has no page to open: name a folder"))?;
    let shown = match &folder { Some(id) => s.entry_by_id(id).map(|e| s.label(e)).unwrap_or_default(), None => s.top_name(&key) };
    Ok((Target::Folder { top: app_key(s, &key)?, folder }, shown))
}

fn launch(url: &str) -> R<()> {
    if let Some(p) = fdl_core::app_dirs::env_os("OH_MY_NOTES_OPEN_LOG", "OH_MY_NOTE_OPEN_LOG") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).map_err(|e| fail("launch", e.to_string()))?;
        return writeln!(f, "{url}").map_err(|e| fail("launch", e.to_string()));
    }
    let mut cmd = if cfg!(target_os = "macos") { std::process::Command::new("open") }
        else if cfg!(windows) { let mut c = std::process::Command::new("rundll32"); c.arg("url.dll,FileProtocolHandler"); c }
        else { std::process::Command::new("xdg-open") };
    let o = cmd.arg(url).output().map_err(|e| fail("launch", format!("could not hand the link to the system: {e}")))?;
    if !o.status.success() {
        return Err(fail("launch", format!("the system could not open the link: {}", String::from_utf8_lossy(&o.stderr).trim())).hint("is Oh My Notes installed? Its installer registers ohmynotes:// links"));
    }
    Ok(())
}
