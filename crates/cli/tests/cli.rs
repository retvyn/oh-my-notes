use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use fdl_core::vfs::TestDir;

use fdl_core::model::{Document, RichText};
use fdl_core::store::Store;

fn library(docs: &[(&str, &str)]) -> TestDir {
    let dir = TestDir::inside("ohmynotes-cli-test", "lib");
    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    for (title, md) in docs {
        let blocks = fdl_core::paste::markdown_to_blocks(md, fdl_core::paste::Off { file: true, ..Default::default() });
        store.create_from(&Document { title: RichText::plain(*title), blocks, ..Default::default() }).unwrap();
    }
    dir
}

fn omn(lib: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_omn")).env("OH_MY_NOTES_NO_TELEMETRY", "1").arg("--library").arg(lib).args(args).output().unwrap()
}

fn ok(lib: &Path, args: &[&str]) -> String {
    let o = omn(lib, args);
    assert!(o.status.success(), "omn {args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

fn json(lib: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = vec!["--json"];
    a.extend_from_slice(args);
    serde_json::from_str(&ok(lib, &a)).unwrap()
}

fn script(lib: &Path, code: &str, extra: &[&str]) -> Output {
    let mut a = vec!["run", "-e", code];
    a.extend_from_slice(extra);
    omn(lib, &a)
}

fn at(r: &serde_json::Value) -> String { r.as_str().unwrap().split('~').next().unwrap().to_string() }

const PLAN: &str = "# Goals\nShip the CLI.\n\n## Tasks\n- [ ] write the guide\n- [x] parse arguments\n- [ ] measure agents\n\n# Notes\nNothing yet.";

#[test]
fn reads_outline_blocks_and_search() {
    let lib = library(&[("Plan", PLAN), ("Other", "Unrelated text.")]);
    let o = json(&lib, &["outline", "Plan"]);
    let heads: Vec<(String, String)> = o["headings"].as_array().unwrap().iter().map(|h| (at(&h["ref"]), h["text"].as_str().unwrap().into())).collect();
    assert_eq!(heads, [("#1".into(), "Goals".into()), ("#3".into(), "Tasks".into()), ("#7".into(), "Notes".into())]);
    let open = json(&lib, &["blocks", "Plan", "--kind", "todo", "--undone"]);
    let texts: Vec<&str> = open["blocks"].as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["write the guide", "measure agents"]);
    let section = ok(&lib, &["read", "Plan#Tasks", "--section"]);
    assert!(section.contains("- [ ] write the guide") && !section.contains("Nothing yet"), "{section}");
    let found = json(&lib, &["find", "MEASURE"]);
    assert_eq!(found["total"], 1);
    assert_eq!(at(&found["results"][0]["hits"][0]["ref"]), "#6");
    let missing = omn(&lib, &["read", "Pla"]);
    assert_eq!(missing.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("did you mean: Plan.xml"));
}

#[test]
fn writes_check_the_revision() {
    let lib = library(&[("Plan", PLAN)]);
    let rev = json(&lib, &["outline", "Plan"])["rev"].as_str().unwrap().to_string();
    let w = json(&lib, &["insert", "Plan#6", "--md", "- [ ] ship it", "--expect-rev", &rev]);
    assert_eq!(at(&w["inserted"][0]["ref"]), "#7");
    assert_ne!(w["changes"][0]["rev"].as_str().unwrap(), rev);
    let stale = omn(&lib, &["delete", "Plan#1", "--expect-rev", &rev]);
    assert_eq!(stale.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale_rev"));
    assert!(ok(&lib, &["read", "Plan"]).contains("Goals"), "the stale delete must not have run");
}

#[test]
fn dry_run_writes_nothing() {
    let lib = library(&[("Plan", PLAN)]);
    let before = std::fs::read(lib.join("Plan.xml")).unwrap();
    let out = ok(&lib, &["replace", "Plan#Notes", "--section", "--md", "# Notes\nAll done.", "--dry-run"]);
    assert!(out.contains("+ All done.") && out.contains("- Nothing yet.") && out.contains("dry run"), "{out}");
    assert_eq!(std::fs::read(lib.join("Plan.xml")).unwrap(), before);
}

#[test]
fn a_failing_script_writes_nothing() {
    let lib = library(&[("Plan", PLAN)]);
    let before = std::fs::read(lib.join("Plan.xml")).unwrap();
    let o = script(&lib, "const d = lib.doc('Plan'); d.append('lost'); lib.create('Lost too'); throw new Error('boom');", &[]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("boom (line 1); nothing was written"), "{err}");
    assert_eq!(std::fs::read(lib.join("Plan.xml")).unwrap(), before);
    assert!(!lib.join("Lost too.xml").exists());
}

#[test]
fn set_turns_heading_auto_numbering_on_and_off() {
    let lib = library(&[("Plan", PLAN)]);
    let file = || std::fs::read_to_string(lib.join("Plan.xml")).unwrap();
    assert!(ok(&lib, &["help", "set"]).contains("--seq-auto"));
    assert!(ok(&lib, &["set", "Plan#Goals", "--seq-auto"]).contains("set #1"));
    assert_eq!(json(&lib, &["blocks", "Plan", "--kind", "h1"])["blocks"][0]["seq_auto"], true);
    assert_eq!(json(&lib, &["read", "Plan", "--as", "json"])["blocks"][0]["seq_auto"], true);
    let outline = json(&lib, &["outline", "Plan"]);
    let seq = |text: &str| outline["headings"].as_array().unwrap().iter().find(|h| h["text"] == text).unwrap()["seq_auto"].clone();
    assert_eq!((seq("Goals"), seq("Notes")), (serde_json::json!(true), serde_json::json!(false)));
    assert!(file().contains("<h1 seq=\"auto\">Goals</h1>"), "{}", file());
    ok(&lib, &["set", "Plan#Goals", "--no-seq-auto"]);
    assert_eq!(json(&lib, &["blocks", "Plan", "--kind", "h1"])["blocks"][0]["seq_auto"], false);
    assert!(!file().contains("seq=\"auto\""), "{}", file());
    ok(&lib, &["insert", "Plan", "--md", "## Appendix"]);
    ok(&lib, &["set", "Plan#Appendix", "--seq-auto"]);
    assert!(file().contains("<h2 seq=\"auto\">Appendix</h2>"), "{}", file());
    ok(&lib, &["set", "Plan#Appendix", "--kind", "h2"]);
    assert!(!file().contains("seq=\"auto\""));
    ok(&lib, &["set", "Plan#Appendix", "--kind", "h2", "--seq-auto"]);
    assert!(file().contains("<h2 seq=\"auto\">Appendix</h2>"));
    let todo = at(&json(&lib, &["blocks", "Plan", "--kind", "todo", "--undone"])["blocks"][0]["ref"]);
    let o = omn(&lib, &["set", &format!("Plan{todo}"), "--seq-auto"]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.starts_with("error[bad_kind]") && err.contains("only headings"), "{err}");
    for args in [&["set", "Plan#Goals", "--seq-auto", "--no-seq-auto"][..], &["set", "Plan#Goals", "--seq-auto=maybe"][..], &["set", "Plan#Goals", "--no-seq-auto=true"][..]] {
        let o = omn(&lib, args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[usage]"), "{args:?}");
    }
    let o = omn(&lib, &["call", "set", r##"{"doc": "Plan", "at": "#1", "seq_auto": "yes"}"##]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[bad_args]"));
    let o = omn(&lib, &["read", "Plan", "--seq-auto"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("apply to `omn set` only"));
    ok(&lib, &["new", "Note", "--kind", "md", "--md", "## T"]);
    let before = std::fs::read(lib.join("Note.md")).unwrap();
    let o = omn(&lib, &["set", "Note#T", "--seq-auto"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("Markdown"), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(std::fs::read(lib.join("Note.md")).unwrap(), before);
}

#[test]
fn api_errors_keep_their_code() {
    let lib = library(&[("Plan", PLAN)]);
    let o = script(&lib, "lib.doc('Plan').remove('#40')", &[]);
    assert_eq!(o.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[stale_ref]"));
    let caught = script(&lib, "try { lib.doc('nope') } catch (e) { return e.code }", &[]);
    assert_eq!(String::from_utf8_lossy(&caught.stdout).trim(), "not_found");
}

#[test]
fn ids_survive_edits_within_a_script() {
    let lib = library(&[("Plan", PLAN)]);
    let out = ok(&lib, &["run", "-e", "const d = lib.doc('Plan'); const t = d.blocks({ kind: 'todo', grep: 'measure' })[0]; d.prepend('First line'); d.setDone(t); d.move(t, 'start'); return d.block(t).ref + ' ' + d.block(t).done"]);
    assert!(out.starts_with("#1~") && out.lines().next().unwrap().ends_with(" true"), "{out}");
    assert!(out.contains("saved Plan.xml"));
    let first = json(&lib, &["blocks", "Plan"])["blocks"][0].clone();
    assert_eq!((first["text"].as_str(), first["done"].as_bool()), (Some("measure agents"), Some(true)));
}

#[test]
fn a_script_spans_documents_and_folders() {
    let lib = library(&[("Plan", PLAN), ("Week", "- [ ] call the printer\n- [x] done already")]);
    let code = "lib.mkdir('Inbox'); let md = ''; for (const e of lib.ls()) { const t = lib.doc(e.path).blocks({ kind: 'todo', done: false }); if (t.length) md += `## ${e.title}\\n` + t.map(x => `- [ ] ${x.text}`).join('\\n') + '\\n\\n'; } return lib.create('Todos', { folder: 'Inbox', md }).path";
    let out = ok(&lib, &["run", "-e", code]);
    assert!(out.starts_with("Inbox/Todos.xml") && out.contains("folder created Inbox"), "{out}");
    let todos = json(&lib, &["blocks", "Inbox/Todos", "--kind", "todo"]);
    assert_eq!(todos["blocks"].as_array().unwrap().len(), 3);
}

#[test]
fn moving_a_document_and_trashing_it() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["mkdir", "Archive"]);
    let out = ok(&lib, &["mv", "Plan", "Archive"]);
    assert!(out.contains("moved Archive/Plan.xml"), "{out}");
    ok(&lib, &["rename", "Archive/Plan", "Old plan"]);
    assert!(lib.join("Archive/Old plan.xml").exists());
    ok(&lib, &["rm", "Old plan"]);
    assert!(!lib.join("Archive/Old plan.xml").exists());
    assert_eq!(json(&lib, &["ls", "-r", "--kind", "doc"]).as_array().unwrap().len(), 0);
}

#[test]
fn runaway_scripts_stop() {
    let lib = library(&[("Plan", PLAN)]);
    let o = script(&lib, "lib.doc('Plan').append('x'); while (true) {}", &["--timeout", "1"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[timeout]"));
    assert!(!ok(&lib, &["read", "Plan"]).contains("\nx\n"));
}

#[test]
fn the_sandbox_has_no_files_or_network() {
    let lib = library(&[]);
    let out = ok(&lib, &["run", "-e", "return [typeof require, typeof fetch, typeof process, typeof std, typeof os].join(' ')"]);
    assert_eq!(out.trim(), "undefined undefined undefined undefined undefined");
}

#[test]
fn reads_a_data_table() {
    let lib = library(&[]);
    let mut store = Store::open_at(lib.to_path_buf()).unwrap();
    store.create_table_in("Books", &fdl_core::table::Base::blank_named(0, "Shelf", "Column"), None).unwrap();
    drop(store);
    let t = json(&lib, &["table", "Books"]);
    assert_eq!(t["table"], "Shelf");
    assert_eq!(t["fields"][0], "Column 1");
    assert_eq!(t["rows"].as_array().unwrap().len(), 5);
    let edit = omn(&lib, &["insert", "Books", "--md", "x"]);
    assert!(String::from_utf8_lossy(&edit.stderr).starts_with("error[read_only]"));
}

#[test]
fn not_a_library() {
    let dir = fdl_core::vfs::TestDir::new("ohmynotes-cli-test-empty");
    std::fs::create_dir_all(&dir).unwrap();
    let o = omn(&dir, &["ls"]);
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[no_library]"));
    assert!(!dir.join(".ohmynote").exists(), "the CLI must not turn a folder into a library");
}

#[test]
fn a_library_begun_but_never_written_opens_empty() {
    let dir = fdl_core::vfs::TestDir::new("ohmynotes-cli-test-begun");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".ohmynote")).unwrap();
    let o = omn(&dir, &["ls", "-r", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap(), serde_json::json!([]));
    assert!(ok(&dir, &["new", "First", "--md", "hello"]).contains("First"));
    assert!(dir.join("First.xml").is_file());
}

#[test]
fn refs_find_their_block_after_others_edit() {
    let lib = library(&[("Plan", PLAN)]);
    let notes = json(&lib, &["outline", "Plan"])["headings"][2]["ref"].as_str().unwrap().to_string();
    assert!(notes.starts_with("#7~"), "{notes}");
    ok(&lib, &["insert", "Plan", "--start", "--md", "Added by someone else"]);
    ok(&lib, &["set", &format!("Plan{notes}"), "--text", "Notes, renamed"]);
    assert_eq!(json(&lib, &["blocks", "Plan", "--kind", "h1"])["blocks"][1]["text"], "Notes, renamed");
    let stale = omn(&lib, &["delete", &format!("Plan{notes}")]);
    assert_eq!(stale.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&stale.stderr).contains("no longer the one you read"));
}

#[test]
fn find_wants_every_word_and_ranks_titles_first() {
    let lib = library(&[("Budget notes", "Travel plans."), ("Trip", "The budget for travel is small."), ("Other", "budget only")]);
    let r = json(&lib, &["find", "budget", "travel"]);
    assert_eq!(r["total"], 2);
    let r = json(&lib, &["find", "budget", "notes"]);
    assert_eq!(r["results"][0]["path"], "Budget notes.xml");
    let r = json(&lib, &["find", "budget"]);
    assert_eq!(r["results"][0]["path"], "Budget notes.xml", "a title match first: {r}");
}

#[test]
fn long_reads_are_cut_with_a_hint() {
    let long = "word ".repeat(20_000);
    let lib = library(&[("Long", &long)]);
    let out = ok(&lib, &["read", "Long"]);
    assert!(out.contains("[truncated") && out.chars().count() < 41_000);
    assert!(!ok(&lib, &["read", "Long", "--max-chars", "0"]).contains("[truncated"));
}

#[test]
fn data_table_rows_are_written_in_one_commit() {
    let lib = library(&[]);
    ok(&lib, &["new", "Books", "--kind", "table", "--csv", "Title,Pages,Read\nDune,412,false\n"]);
    let t = json(&lib, &["table", "Books"]);
    assert_eq!(t["schema"][1]["type"], "number");
    let added = json(&lib, &["table", "add", "Books", "--set", "Title=Emma", "--set", "Pages=320"]);
    let id = added["added"][0].as_str().unwrap().to_string();
    ok(&lib, &["table", "update", "Books", &id, "--set", "Read=true"]);
    let rows = json(&lib, &["table", "Books"])["rows"].clone();
    assert_eq!((rows[1]["Title"].as_str(), rows[1]["Pages"].as_str()), (Some("Emma"), Some("320")));
    assert_ne!(rows[1]["Read"], "", "the checkbox is set");
    let o = script(&lib, "const b = lib.doc('Books'); b.addRows([{ Title: 'Lost' }]); throw new Error('no')", &[]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(json(&lib, &["table", "Books"])["total"], 2);
    let bad = omn(&lib, &["table", "add", "Books", "--set", "Nope=1"]);
    assert!(String::from_utf8_lossy(&bad.stderr).contains("no field \"Nope\""));
    ok(&lib, &["table", "delete", "Books", &id]);
    assert_eq!(json(&lib, &["table", "Books"])["total"], 1);
}

#[test]
fn boards_take_element_skeletons() {
    let lib = library(&[]);
    ok(&lib, &["new", "Flow", "--kind", "board"]);
    let els = r#"[{"type":"rectangle","id":"a","x":0,"y":0,"label":{"text":"Start"}},{"type":"ellipse","id":"b","x":300,"y":0,"label":{"text":"End"}},{"type":"arrow","start":{"id":"a"},"end":{"id":"b"}}]"#;
    let added = json(&lib, &["board", "add", "Flow", "--elements", els]);
    assert_eq!(added["added"].as_array().unwrap().len(), 3, "labels are not named back: {added}");
    let b = json(&lib, &["board", "Flow"]);
    let arrow = b["elements"].as_array().unwrap().iter().find(|e| e["type"] == "arrow").unwrap().clone();
    assert_eq!((arrow["from"].as_str(), arrow["to"].as_str()), (Some("a"), Some("b")));
    assert!(b["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Start"));
    ok(&lib, &["board", "rm", "Flow", "b"]);
    let left = json(&lib, &["board", "Flow"])["elements"].as_array().unwrap().iter().filter(|e| e.get("in").is_none()).count();
    assert_eq!(left, 2);
    assert!(std::fs::read_to_string(lib.join("Flow.excalidraw")).unwrap().contains("\"type\": \"excalidraw\""));
}

#[test]
fn history_undoes_a_save() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["set", "Plan#2", "--text", "Ship it all"]);
    let h = json(&lib, &["history", "Plan"]);
    assert!(!h["versions"].as_array().unwrap().is_empty());
    assert!(ok(&lib, &["history", "Plan", "1"]).contains("+ Ship it all"));
    ok(&lib, &["restore", "Plan", "1"]);
    assert!(ok(&lib, &["read", "Plan"]).contains("Ship the CLI."));
    ok(&lib, &["restore", "Plan", "1"]);
    assert!(ok(&lib, &["read", "Plan"]).contains("Ship it all"));
}

#[test]
fn trash_and_back() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["rm", "Plan"]);
    assert!(ok(&lib, &["trash"]).contains("Plan"));
    ok(&lib, &["untrash", "Plan"]);
    assert!(lib.join("Plan.xml").exists());
    assert!(!ok(&lib, &["trash"]).contains("Plan"));
}

#[test]
fn imports_files_but_not_from_scripts() {
    let lib = library(&[]);
    let src = lib.with_extension("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("note.md"), "# Note\n\n- [ ] from outside\n").unwrap();
    std::fs::write(src.join("data.csv"), "Name,Count\nA,1\nB,2\n").unwrap();
    ok(&lib, &["mkdir", "In"]);
    let out = ok(&lib, &["import", src.join("note.md").to_str().unwrap(), src.join("data.csv").to_str().unwrap(), "--in", "In"]);
    assert!(out.contains("imported In/note.md") && out.contains("imported In/data.sqlite"), "{out}");
    assert_eq!(json(&lib, &["blocks", "In/note.md", "--kind", "todo"])["blocks"][0]["text"], "from outside");
    assert_eq!(json(&lib, &["table", "In/data.sqlite"])["total"], 2);
    let o = script(&lib, &format!("lib.call('import', {{ path: {:?} }})", src.join("note.md").to_str().unwrap()), &[]);
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[sandbox]"));
}

#[test]
fn path_prints_the_file_and_takes_it_back() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["mkdir", "Work"]);
    ok(&lib, &["new", "Report", "--in", "Work", "--md", "Weekly."]);
    let v = json(&lib, &["path", "Report"]);
    let file = v["file"].as_str().unwrap().to_string();
    assert!(Path::new(&file).is_file() && Path::new(&file).starts_with(&lib), "{file}");
    assert_eq!(v["relative"], "Work/Report.xml");
    assert_eq!(ok(&lib, &["path", "Report"]).trim(), file);
    assert_eq!(ok(&lib, &["path", "Report", "--relative"]).trim(), "Work/Report.xml");
    assert!(ok(&lib, &["read", &file]).contains("Weekly."));
    assert!(ok(&lib, &["read", "Work/Report.xml"]).contains("Weekly."));
    let dir = json(&lib, &["path", "Work"]);
    assert!(Path::new(dir["file"].as_str().unwrap()).is_dir());
    assert_eq!(dir["relative"], "Work");
}

#[test]
fn every_command_has_help() {
    let lib = library(&[]);
    for c in ["ls", "find", "outline", "read", "blocks", "links", "path", "check", "new", "mkdir", "insert", "replace", "delete", "move", "set", "rename", "mv", "rm", "table", "board", "history", "restore", "trash", "untrash", "import", "run", "call", "mcp", "guide", "folders", "open", "duplicate", "pin", "replace-text", "tidy-spacing", "settings", "assets", "info", "props", "convert", "export", "batch"] {
        let out = ok(&lib, &["help", c]);
        assert!(out.starts_with(&format!("omn {c}")), "{c}: {out}");
    }
    assert!(ok(&lib, &["insert", "--help"]).contains("--after"));
}

#[test]
fn serves_mcp() {
    use std::io::Write;
    let lib = library(&[("Plan", PLAN)]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_omn")).env("OH_MY_NOTES_NO_TELEMETRY", "1").args(["mcp", "--library"]).arg(&lib)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let msgs = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"omn","arguments":{"args":["outline","Plan"]}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"omn_run","arguments":{"code":"lib.doc('Plan').append('via mcp'); return 1"}}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"omn","arguments":{"args":["read","Nope"]}}}"#,
    ];
    child.stdin.as_mut().unwrap().write_all((msgs.join("\n") + "\n").as_bytes()).unwrap();
    drop(child.stdin.take());
    let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    let replies: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(replies.len(), 5, "the notification gets no reply: {out}");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "omn");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert!(replies[2]["result"]["content"][0]["text"].as_str().unwrap().contains("Goals"));
    assert_eq!(replies[3]["result"]["isError"], false);
    assert!(ok(&lib, &["read", "Plan"]).contains("via mcp"));
    assert_eq!(replies[4]["result"]["isError"], true);
}

#[test]
fn wiki_links_become_mentions_that_follow_moves() {
    let lib = library(&[("Plan", PLAN), ("Notes", "Some notes.")]);
    ok(&lib, &["insert", "Notes", "--md", "See [[Plan]] and [the plan](Plan.xml), not [the web](https://example.com)."]);
    let links = json(&lib, &["links", "Notes"]);
    assert_eq!((links["out"].as_array().unwrap().len(), links["out"][0]["to"].as_str()), (1, Some("Plan.xml")), "both mention Plan, one line: {links}");
    assert!(json(&lib, &["links", "Plan"])["back"][0]["from"] == "Notes.xml");
    assert!(ok(&lib, &["read", "Notes"]).contains("See [[Plan]] and [[Plan]], not [the web](https://example.com)."));
    ok(&lib, &["mkdir", "Old"]);
    ok(&lib, &["mv", "Plan", "Old"]);
    assert!(ok(&lib, &["read", "Notes"]).contains("See [[Old/Plan]]"));
    let missing = omn(&lib, &["insert", "Notes", "--md", "[[Nowhere]]"]);
    assert_eq!(missing.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("[[Nowhere]]: no such document"));
    ok(&lib, &["set", "Notes#1", "--text", "Now about [[Old/Plan]]"]);
    assert_eq!(json(&lib, &["links", "Notes"])["out"].as_array().unwrap().len(), 2, "a mention in each of two blocks");
}

#[test]
fn sections_can_be_extended_and_read_without_their_heading() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["insert", "Plan", "--end-of", "Tasks", "--md", "- [ ] review"]);
    let tasks = json(&lib, &["read", "Plan#Tasks", "--section", "--as", "json"])["blocks"].clone();
    assert_eq!(tasks.as_array().unwrap().last().unwrap()["text"], "review");
    let body = ok(&lib, &["read", "Plan#Tasks", "--no-heading"]);
    assert!(!body.contains("## Tasks") && body.contains("- [ ] review"), "{body}");
    let out = ok(&lib, &["run", "-e", "return lib.doc('Plan').markdown('Goals', { section: true, heading: false })"]);
    assert!(out.starts_with("Ship the CLI."), "{out}");
}

#[test]
fn history_says_what_each_save_changed() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["set", "Plan#2", "--text", "Ship it all"]);
    let v = json(&lib, &["history", "Plan"]);
    assert_eq!(v["versions"][0]["then"], "+1 -1", "{v}");
}

#[test]
fn a_board_made_in_a_script_can_be_drawn_on_at_once() {
    let lib = library(&[]);
    ok(&lib, &["run", "-e", "const b = lib.create('Map', { kind: 'board' }); b.addToBoard([{ type: 'rectangle', id: 'x', x: 0, y: 0, label: { text: 'here' } }])"]);
    assert_eq!(json(&lib, &["board", "Map"])["elements"].as_array().unwrap().iter().filter(|e| e.get("in").is_none()).count(), 1);
}

#[test]
fn pictures_from_outside_are_copied_in_at_commit() {
    let lib = library(&[("Plan", PLAN)]);
    let src = lib.with_extension("pics");
    std::fs::create_dir_all(&src).unwrap();
    let png = src.join("chart.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nnot really").unwrap();
    let md = format!("![a chart]({})", png.display());
    ok(&lib, &["insert", "Plan", "--md", &md, "--dry-run"]);
    let assets = Store::assets_in(&lib);
    let count = || std::fs::read_dir(&assets).map(|d| d.count()).unwrap_or(0);
    assert_eq!(count(), 0);
    let o = script(&lib, &format!("lib.doc('Plan').append({md:?})"), &[]);
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("error[sandbox]"));
    let out = ok(&lib, &["insert", "Plan", "--md", &md]);
    assert!(out.contains("copied picture .assets/"), "{out}");
    assert_eq!(count(), 1);
    let xml = std::fs::read_to_string(lib.join("Plan.xml")).unwrap();
    assert!(!xml.contains(src.to_str().unwrap()), "the document points at the copy, not the original");
    std::fs::write(src.join("note.md"), "# Note\n\n![](chart.png)\n").unwrap();
    ok(&lib, &["import", src.join("note.md").to_str().unwrap()]);
    assert_eq!(count(), 1, "re-importing the same image content deduplicates to 1 asset");
    assert!(!std::fs::read_to_string(lib.join("note.md")).unwrap().contains(src.to_str().unwrap()));
    let png2 = src.join("chart2.png");
    std::fs::write(&png2, b"\x89PNG\r\n\x1a\ndifferent bytes").unwrap();
    ok(&lib, &["insert", "Plan", "--md", &format!("![two]({})", png2.display())]);
    assert_eq!(count(), 2);
    ok(&lib, &["insert", "Plan", "--md", &format!("![two again]({})", png2.display())]);
    assert_eq!(count(), 2, "retrying picture_copy produces no duplicate asset");
}

#[test]
fn refs_tell_mentions_apart_and_take_a_second_argument() {
    let lib = library(&[("Plan", PLAN), ("A", "a"), ("B", "b")]);
    let ins = json(&lib, &["insert", "Plan", "--md", "- [[A]]\n- [[B]]"]);
    let (r1, r2) = (ins["inserted"][0]["ref"].as_str().unwrap(), ins["inserted"][1]["ref"].as_str().unwrap());
    assert_ne!(r1.split('~').nth(1), r2.split('~').nth(1), "two mentions, two fingerprints");
    ok(&lib, &["delete", "Plan", "Notes", "--section"]);
    assert!(!ok(&lib, &["read", "Plan"]).contains("Nothing yet"));
    assert!(!ok(&lib, &["read", "A"]).contains("# A"));
}

#[test]
fn markdown_files_keep_wiki_links_and_mentions_show_their_title() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["new", "Note", "--kind", "md", "--md", "## [[Plan]]\n\nsee [[Plan]]"]);
    assert!(std::fs::read_to_string(lib.join("Note.md")).unwrap().contains("## [[Plan]]"));
    assert_eq!(json(&lib, &["links", "Note.md"])["out"][0]["to"], "Plan.xml");
    ok(&lib, &["new", "Doc", "--md", "## [[Plan]]\n\nbody"]);
    assert_eq!(json(&lib, &["outline", "Doc"])["headings"][0]["text"], "Plan");
    assert!(ok(&lib, &["read", "Doc#Plan", "--section"]).contains("body"));
}

#[test]
fn titles_may_hold_a_hash() {
    let lib = library(&[("Issue #1", "first\n\n# Notes\nsecond"), ("Ends#", "the end")]);
    assert!(ok(&lib, &["read", "Ends#"]).contains("the end"));
    assert!(ok(&lib, &["read", "Ends##1"]).contains("the end"));
    assert!(ok(&lib, &["read", "Issue #1"]).contains("first"));
    assert!(ok(&lib, &["read", "Issue #1#Notes", "--section"]).contains("second"));
    assert!(ok(&lib, &["read", "Issue #1.xml#1"]).contains("first"));
    ok(&lib, &["insert", "Issue #1#1", "--md", "after the first"]);
    assert_eq!(json(&lib, &["blocks", "Issue #1"])["blocks"][1]["text"], "after the first");
}

#[test]
fn the_guide_is_the_skills_reference() {
    let lib = library(&[]);
    let repo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/oh-my-notes/references/guide.md")).unwrap();
    assert_eq!(ok(&lib, &["guide"]).replace("\r\n", "\n"), repo.replace("\r\n", "\n"));
    if !repo.is_empty() {
        assert!(!omn(&lib, &["skill", "install"]).stdout.is_empty(), "omn skill is the guide too; nothing installs");
    }
    let skill_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/oh-my-notes/SKILL.md");
    if skill_path.is_file() {
        let skill = std::fs::read_to_string(&skill_path).unwrap().replace("\r\n", "\n");
        assert!(skill.starts_with("---\nname: oh-my-notes\ndescription: "), "the frontmatter comes first");
    }
}

fn two_folders(work: &[(&str, &str)], personal: &[(&str, &str)]) -> (PathBuf, PathBuf, PathBuf, TestDir) {
    let (mut dirs, file, base) = top_folders(&[("Work", work), ("Personal", personal)]);
    (dirs.remove(0), dirs.remove(0), file, base)
}

fn top_folders(list: &[(&str, &[(&str, &str)])]) -> (Vec<PathBuf>, PathBuf, TestDir) {
    let base = TestDir::new("ohmynotes-cli-folders");
    let mut dirs = vec![];
    for (name, docs) in list {
        let dir = base.join(name);
        let mut store = Store::open_at(dir.clone()).unwrap();
        for (title, md) in *docs {
            let blocks = fdl_core::paste::markdown_to_blocks(md, fdl_core::paste::Off { file: true, ..Default::default() });
            store.create_from(&Document { title: RichText::plain(*title), blocks, ..Default::default() }).unwrap();
        }
        dirs.push(dir);
    }
    let list = serde_json::json!({ "v": 1, "folders": dirs.iter().enumerate().map(|(i, d)| serde_json::json!({ "key": format!("k{i}"), "path": d })).collect::<Vec<_>>() });
    let file = base.join("folders.json");
    std::fs::write(&file, list.to_string()).unwrap();
    (dirs, file, base)
}

fn folders_run(file: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_omn")).env("OH_MY_NOTES_NO_TELEMETRY", "1").env_remove("OH_MY_NOTES_HOME").env_remove("OH_MY_NOTE_HOME").env_remove("OH_MY_NOTE_FOLDERS").env("OH_MY_NOTES_FOLDERS", file).args(args).output().unwrap()
}

fn folders_ok(file: &Path, args: &[&str]) -> String {
    let o = folders_run(file, args);
    assert!(o.status.success(), "omn {args:?} failed: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

fn folders_json(file: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = vec!["--json"];
    a.extend_from_slice(args);
    serde_json::from_str(&folders_ok(file, &a)).unwrap()
}

#[test]
fn paths_start_at_the_top_folders() {
    let (work, personal, file, _base) = two_folders(&[("Plan", PLAN), ("Budget", "Rent and food.")], &[("Plan", "# Garden\nPlant the tomatoes."), ("Recipes", "Bread: flour, water, salt.")]);
    let tops = folders_json(&file, &["ls"]);
    let names: Vec<&str> = tops.as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(names, ["Work", "Personal"]);
    assert!(tops.as_array().unwrap().iter().all(|e| e["top"] == true && e["documents"] == 2));
    let all = folders_json(&file, &["ls", "-r"]);
    let docs: Vec<&str> = all.as_array().unwrap().iter().filter(|e| e["kind"] != "folder").map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(docs, ["Personal/Plan.xml", "Personal/Recipes.xml", "Work/Budget.xml", "Work/Plan.xml"]);
    assert!(folders_ok(&file, &["ls", "Work"]).contains("Work/Budget.xml"));
    let found = folders_json(&file, &["find", "flour"]);
    assert_eq!((found["total"].as_u64(), found["results"][0]["path"].as_str()), (Some(1), Some("Personal/Recipes.xml")));
    let o = folders_run(&file, &["read", "Plan"]);
    assert_eq!(o.status.code(), Some(3));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("error[ambiguous]") && err.contains("Work/Plan.xml") && err.contains("Personal/Plan.xml") && err.contains("full path"), "{err}");
    assert!(folders_ok(&file, &["read", "personal/Plan"]).contains("Plant the tomatoes"), "the folder's name in any case");
    assert!(folders_ok(&file, &["read", "Work/Plan.xml"]).contains("Ship the CLI"));
    assert!(folders_ok(&file, &["read", work.join("Plan.xml").to_str().unwrap()]).contains("Ship the CLI"), "a path on disk");
    assert!(folders_ok(&file, &["read", "Budget"]).contains("Rent"), "a title only one document has needs no folder");
    let id = all.as_array().unwrap().iter().find(|e| e["path"] == "Personal/Plan.xml").unwrap()["id"].as_str().unwrap().to_string();
    folders_ok(&file, &["insert", &id, "--md", "Water daily."]);
    assert!(std::fs::read_to_string(personal.join("Plan.xml")).unwrap().contains("Water daily."));
    assert!(!std::fs::read_to_string(work.join("Plan.xml")).unwrap().contains("Water daily."));
    let only = folders_json(&file, &["ls", "Work"]);
    assert!(only.as_array().unwrap().iter().all(|e| e["path"].as_str().unwrap().starts_with("Work/")) && only.as_array().unwrap().len() == 2);
    let o = folders_run(&file, &["ls", "Attic"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[not_found]"));
    let lib = ok(&personal, &["ls"]);
    assert!(lib.contains("Recipes.xml") && !lib.contains("Personal/") && !lib.contains("Budget"), "{lib}");
}

#[test]
fn two_folders_of_one_name_are_told_apart_by_key() {
    let base = TestDir::new("ohmynotes-cli-twins");
    let (a, b) = (base.join("one/笔记"), base.join("two/笔记"));
    for (dir, title) in [(&a, "甲"), (&b, "乙")] {
        let mut store = Store::open_at(dir.clone()).unwrap();
        store.create_from(&Document { title: RichText::plain(title), ..Default::default() }).unwrap();
    }
    let file = base.join("folders.json");
    std::fs::write(&file, serde_json::json!({ "v": 1, "folders": [{ "key": "ka", "path": a }, { "key": "kb", "path": b }] }).to_string()).unwrap();
    let o = folders_run(&file, &["ls", "笔记"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("error[ambiguous]") && err.contains(a.to_str().unwrap()) && err.contains("key kb"), "{err}");
    assert!(folders_ok(&file, &["ls", "kb"]).contains("笔记/乙.xml"));
    assert_eq!(folders_json(&file, &["read", "ka/甲"])["title"], "甲");
}

#[test]
fn new_documents_land_in_one_folder() {
    let (work, personal, file, _base) = two_folders(&[("Plan", PLAN)], &[("Recipes", "Bread.")]);
    let out = folders_ok(&file, &["new", "Inbox", "--md", "first"]);
    assert!(out.contains("created Work/Inbox.xml"), "{out}");
    assert!(work.join("Inbox.xml").is_file() && !personal.join("Inbox.xml").exists());
    assert!(folders_ok(&file, &["new", "Shopping", "--in", "Personal"]).contains("created Personal/Shopping.xml"));
    assert!(personal.join("Shopping.xml").is_file());
    folders_ok(&file, &["mkdir", "Kitchen", "--in", "Personal"]);
    let out = folders_ok(&file, &["new", "Soup", "--in", "Personal/Kitchen"]);
    assert!(out.contains("Personal/Kitchen/Soup.xml") && personal.join("Kitchen/Soup.xml").is_file(), "{out}");
    assert!(folders_ok(&file, &["new", "Stew", "--in", "Kitchen"]).contains("Personal/Kitchen/Stew.xml"));
    let o = folders_run(&file, &["new", "Pie", "--in", "Work/Kitchen"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[not_found]"));
    assert!(!work.join("Kitchen").exists());
    let made = folders_json(&file, &["new", "Notes", "--dry-run"]);
    assert_eq!(made["path"], "Work/Notes.xml");
    let o = folders_run(&file, &["mv", "Work/Plan", "/"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[bad_args]"));
    assert!(work.join("Plan.xml").is_file());
    let out = folders_ok(&file, &["mv", "Work/Plan", "Personal/Kitchen"]);
    assert!(out.contains("moved across Personal/Kitchen/Plan.xml") && personal.join("Kitchen/Plan.xml").is_file() && !work.join("Plan.xml").exists(), "{out}");
    folders_ok(&file, &["rm", "Personal/Shopping"]);
    let trash = folders_json(&file, &["trash"]);
    assert_eq!(trash["items"][0]["folder"], "Personal");
    folders_ok(&file, &["untrash", "Shopping"]);
    assert!(personal.join("Shopping.xml").is_file());
}

#[test]
fn a_missing_folder_is_listed_and_the_rest_work() {
    let (work, personal, file, _base) = two_folders(&[("Plan", PLAN)], &[("Recipes", "Bread.")]);
    fdl_core::objects::settle(&work);
    std::fs::remove_dir_all(&work).unwrap();
    let list_json = folders_json(&file, &["ls"]);
    let list = list_json.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0]["path"].as_str(), list[0]["available"].as_bool()), (Some("Work"), Some(false)));
    assert!(list[0]["error"].as_str().unwrap().contains("not there"));
    assert_eq!((list[1]["path"].as_str(), list[1]["documents"].as_u64(), list[1]["default"].as_bool()), (Some("Personal"), Some(1), Some(true)));
    let text = folders_ok(&file, &["ls"]);
    assert!(text.contains("unavailable") && text.contains(&personal.display().to_string()), "{text}");
    assert!(folders_ok(&file, &["read", "Recipes"]).contains("Bread."));
    folders_ok(&file, &["new", "Later"]);
    assert!(personal.join("Later.xml").is_file() && !work.exists(), "a missing top-level folder is never made anew");
    let o = folders_run(&file, &["ls", "Work"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[unavailable]"));
    std::fs::write(&file, r#"{"v":1,"folders":[]}"#).unwrap();
    let o = folders_run(&file, &["ls"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("error[no_library]"));
}

#[test]
fn wiki_links_look_in_their_own_folder_first() {
    let (dirs, file, _base) = top_folders(&[
        ("Work", &[("Plan", "Ship it."), ("Notes", "Today.")]),
        ("Personal", &[("Plan", "Plant tomatoes."), ("Garden", "Beds."), ("Recipes", "Bread.")]),
        ("Attic", &[("Recipes", "Old ones.")]),
    ]);
    let links = |doc: &str| -> Vec<String> {
        folders_json(&file, &["links", doc])["out"].as_array().unwrap().iter().map(|l| l["to"].as_str().unwrap().to_string()).collect()
    };
    folders_ok(&file, &["insert", "Notes", "--md", "See [[Plan]]."]);
    assert_eq!(links("Notes"), ["Work/Plan.xml"]);
    folders_ok(&file, &["insert", "Work/Notes", "--md", "And [[Garden]]."]);
    assert_eq!(links("Notes"), ["Work/Plan.xml", "Personal/Garden.xml"]);
    folders_ok(&file, &["insert", "Notes", "--md", "Also [[Attic/Recipes]]."]);
    assert_eq!(links("Notes"), ["Work/Plan.xml", "Personal/Garden.xml", "Attic/Recipes.xml"]);
    let before = std::fs::read_to_string(dirs[0].join("Notes.xml")).unwrap();
    let o = folders_run(&file, &["insert", "Notes", "--md", "Bake from [[Recipes]]."]);
    assert_eq!(o.status.code(), Some(3));
    let err = String::from_utf8_lossy(&o.stderr);
    let ids: Vec<String> = folders_json(&file, &["ls", "-r"]).as_array().unwrap().iter().filter(|e| e["path"].as_str().unwrap().ends_with("/Recipes.xml")).map(|e| e["id"].as_str().unwrap().to_string()).collect();
    assert!(err.contains("error[ambiguous]") && err.contains("Personal/Recipes.xml (id ") && err.contains("Attic/Recipes.xml (id ") && ids.iter().all(|id| err.contains(id.as_str())) && err.contains("[["), "{err}");
    assert_eq!(std::fs::read_to_string(dirs[0].join("Notes.xml")).unwrap(), before);
    let personal_plan = folders_json(&file, &["ls", "Personal"]).as_array().unwrap().iter().find(|e| e["path"] == "Personal/Plan.xml").unwrap()["id"].as_str().unwrap().to_string();
    folders_ok(&file, &["insert", "Notes", "--md", &format!("The other [[{personal_plan}]].")]);
    let md = folders_json(&file, &["read", "Work/Notes"])["text"].as_str().unwrap().to_string();
    assert!(md.contains("[[Plan]]") && md.contains("[[Garden]]") && md.contains(&format!("[[{personal_plan}]]")), "{md}");
    folders_ok(&file, &["new", "Copy", "--md", &md]);
    assert_eq!(links("Copy"), links("Notes"));
    folders_ok(&file, &["new", "Shelf", "--in", "Attic", "--md", "[[Recipes]] and [[Garden]]"]);
    assert_eq!(links("Shelf"), ["Attic/Recipes.xml", "Personal/Garden.xml"]);
    for f in ["A", "B"] { folders_ok(&file, &["mkdir", f, "--in", "Attic"]); folders_ok(&file, &["new", "Box", "--in", &format!("Attic/{f}")]); }
    folders_ok(&file, &["new", "Box", "--in", "Personal"]);
    let o = folders_run(&file, &["insert", "Shelf", "--md", "[[Box]]"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("error[ambiguous]") && err.contains("Attic/A/Box.xml") && err.contains("Attic/B/Box.xml") && !err.contains("Personal/Box"), "{err}");
    assert!(String::from_utf8_lossy(&folders_run(&file, &["insert", "Notes", "--md", "[[Box]]"]).stderr).contains("other top-level folders match"));
}

#[test]
fn folders_add_list_and_remove() {
    let (_, file, _base) = top_folders(&[("Work", &[("Plan", PLAN)])]);
    let base = file.parent().unwrap().to_path_buf();
    let notes = base.join("Notes");
    std::fs::create_dir_all(notes.join("sub")).unwrap();
    std::fs::write(notes.join("a.md"), "# A\n").unwrap();
    let list = folders_json(&file, &["folders"]);
    assert_eq!(list["folders"].as_array().unwrap().len(), 1);
    assert_eq!(list["folders"][0]["default"], true);
    folders_ok(&file, &["folders", "add", notes.to_str().unwrap(), "--dry-run"]);
    assert!(!notes.join(".ohmynote").exists());
    let added = folders_json(&file, &["folders", "add", notes.to_str().unwrap()]);
    assert_eq!(added["added"]["name"], "Notes");
    assert!(notes.join(".ohmynote").is_dir(), "opened where it is");
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["folders"].as_array().unwrap().len(), 2);
    assert!(folders_ok(&file, &["ls", "Notes"]).contains("a.md"), "its documents are listed at once");
    let err = |args: &[&str]| { let o = folders_run(&file, args); assert!(!o.status.success(), "{args:?}"); String::from_utf8_lossy(&o.stderr).into_owned() };
    assert!(err(&["folders", "add", notes.to_str().unwrap()]).starts_with("error[already_open]"));
    assert!(err(&["folders", "add", base.join("nope").to_str().unwrap()]).starts_with("error[not_found]"));
    assert!(err(&["folders", "add", "/", "--dry-run"]).starts_with("error[too_broad]"));
    if let Some(home) = std::env::var_os("HOME") { assert!(err(&["folders", "add", home.to_str().unwrap(), "--dry-run"]).starts_with("error[too_broad]")); }
    if cfg!(target_os = "macos") { assert!(err(&["folders", "add", "/usr", "--dry-run"]).starts_with("error[too_broad]")); }
    let sub = notes.join("sub");
    std::fs::write(sub.join("b.md"), "# B\n").unwrap();
    assert_eq!(folders_json(&file, &["folders", "add", sub.to_str().unwrap()])["added"]["name"], "sub");
    assert!(sub.join(".ohmynote").is_dir() && folders_ok(&file, &["ls", "sub"]).contains("b.md") && folders_ok(&file, &["ls", "Notes/sub"]).contains("b.md"));
    assert!(folders_ok(&file, &["folders", "add", base.to_str().unwrap(), "--dry-run", "--force"]).starts_with("would add"));
    folders_ok(&file, &["folders", "remove", sub.to_str().unwrap()]);
    let code = base.join("code");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("Cargo.toml"), "[package]\n").unwrap();
    folders_ok(&file, &["folders", "add", code.to_str().unwrap()]);
    folders_ok(&file, &["folders", "remove", "notes"]);
    folders_ok(&file, &["folders", "rm", code.to_str().unwrap()]);
    assert!(err(&["folders", "remove", "Notes"]).starts_with("error[not_found]"));
    let left = folders_json(&file, &["folders"]);
    assert_eq!(left["folders"].as_array().unwrap().len(), 1);
    assert_eq!(left["folders"][0]["name"], "Work");
    assert!(notes.join("a.md").is_file() && notes.join(".ohmynote").is_dir() && code.join("Cargo.toml").is_file());
}

#[test]
fn open_hands_over_a_link() {
    let (_, file, _base) = top_folders(&[("Work", &[("Plan", PLAN)])]);
    let caught = file.with_file_name("links.txt");
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_omn")).env("OH_MY_NOTES_NO_TELEMETRY", "1").env_remove("OH_MY_NOTES_HOME").env_remove("OH_MY_NOTE_HOME").env_remove("OH_MY_NOTE_FOLDERS").env("OH_MY_NOTES_FOLDERS", &file).env("OH_MY_NOTES_OPEN_LOG", &caught).args(args).output().unwrap();
    let ok = |args: &[&str]| { let o = run(args); assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr)); serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap() };
    let parse = |v: &serde_json::Value| fdl_core::app_url::Target::parse(v["url"].as_str().unwrap()).unwrap();
    let to_doc = ok(&["--json", "open", "Work/Plan#Tasks", "--dry-run"]);
    assert_eq!(to_doc["launched"], false);
    let fdl_core::app_url::Target::Doc { top, block, .. } = parse(&to_doc) else { panic!("{to_doc}") };
    assert_eq!((top.as_deref(), block.as_deref().map(|b| b.split('~').next().unwrap())), (Some("k0"), Some("#3")));
    assert!(!caught.exists(), "a dry run hands nothing over");
    let launched = ok(&["--json", "open", "Plan#3"]);
    assert_eq!(launched["launched"], true);
    assert_eq!(std::fs::read_to_string(&caught).unwrap().trim(), launched["url"].as_str().unwrap());
    assert_eq!(parse(&ok(&["--json", "open", "Work", "--dry-run"])), fdl_core::app_url::Target::Folder { top: "k0".into(), folder: None });
    assert_eq!(parse(&ok(&["--json", "open", "--trash", "--dry-run"])), fdl_core::app_url::Target::Trash);
    for (args, code) in [(&["open", "Nope"][..], "not_found"), (&["open", "Plan#no such heading"][..], "bad_ref"), (&["open"][..], "usage")] {
        let o = run(args);
        assert!(String::from_utf8_lossy(&o.stderr).starts_with(&format!("error[{code}]")), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let o = run(&["new", "Fresh", "--in", "Work", "--open"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let links = std::fs::read_to_string(&caught).unwrap();
    assert_eq!(links.lines().count(), 2);
    assert!(matches!(fdl_core::app_url::Target::parse(links.lines().last().unwrap()), Ok(fdl_core::app_url::Target::Doc { .. })));
}

#[test]
fn load_is_the_operation_and_open_its_old_name() {
    let lib = library(&[("Plan", PLAN)]);
    let run = |args: &[&str]| omn(&lib, args);
    let loaded = run(&["--json", "call", "load", r#"{"doc": "Plan"}"#]);
    assert!(loaded.status.success() && loaded.stderr.is_empty(), "{}", String::from_utf8_lossy(&loaded.stderr));
    let old = run(&["--json", "call", "open", r#"{"doc": "Plan"}"#]);
    assert!(old.status.success());
    assert_eq!(old.stdout, loaded.stdout);
    assert!(String::from_utf8_lossy(&old.stderr).contains("\"load\""), "{}", String::from_utf8_lossy(&old.stderr));
    let script = run(&["run", "-e", "return lib.doc('Plan').title"]);
    assert!(script.status.success() && script.stderr.is_empty(), "{}", String::from_utf8_lossy(&script.stderr));
    let help = String::from_utf8_lossy(&run(&["help", "call"]).stdout).to_string();
    assert!(help.contains(" load ") && !help.contains(" open "), "{help}");
}

#[test]
fn pins_and_duplicates() {
    let lib = library(&[("Plan", PLAN)]);
    let entry = |lib: &Path, title: &str| json(lib, &["ls"]).as_array().unwrap().iter().find(|e| e["title"] == title).cloned().unwrap_or_default();
    ok(&lib, &["pin", "Plan", "--dry-run"]);
    assert_ne!(entry(&lib, "Plan")["pinned"], true, "a dry run writes nothing");
    ok(&lib, &["pin", "Plan"]);
    assert_eq!(entry(&lib, "Plan")["pinned"], true);
    ok(&lib, &["unpin", "Plan"]);
    assert_ne!(entry(&lib, "Plan")["pinned"], true);
    assert!(ok(&lib, &["duplicate", "Plan"]).contains("duplicated"));
    assert!(ok(&lib, &["read", "Plan 副本"]).contains("Ship the CLI."), "the copy holds the same text");
    ok(&lib, &["duplicate", "Plan", "Template"]);
    assert!(entry(&lib, "Template").is_object());
    let o = script(&lib, "const d = lib.doc('Plan'); d.pin(); d.duplicate('Copy 2');", &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(entry(&lib, "Plan")["pinned"], true);
    assert!(entry(&lib, "Copy 2").is_object());
}

#[test]
fn guide_import_makes_a_folder_of_its_own() {
    let lib = library(&[("Plan", PLAN)]);
    let dry = json(&lib, &["guide", "import", "--lang", "en", "--dry-run"]);
    assert_eq!(dry["committed"], false);
    assert!(!lib.join("Oh My Notes Guide").exists());
    for (lang, name) in [("en", "Oh My Notes Guide"), ("zh", "Oh My Notes 指南"), ("en", "Oh My Notes Guide (2)")] {
        let v = json(&lib, &["guide", "import", "--lang", lang]);
        assert_eq!(v["changes"][0]["path"], name, "{v}");
        assert!(lib.join(name).is_dir());
    }
    let ls = ok(&lib, &["ls"]);
    assert!(ls.contains("Plan") && ls.contains("Oh My Notes 指南/"), "{ls}");
    assert!(ok(&lib, &["ls", "Oh My Notes Guide (2)"]).contains("Welcome to Oh My Notes"));
    let check = json(&lib, &["check"]);
    assert_eq!(check["issues"].as_array().map_or(0, Vec::len), 0, "{check}");
    assert!(!omn(&lib, &["guide", "import", "--lang", "fr"]).status.success());
    assert!(!omn(&lib, &["guide", "import", "--in", "Oh My Notes Guide"]).status.success());
    assert!(ok(&lib, &["guide"]).contains("# omn"));
    let _ = std::fs::remove_dir_all(&lib);
}

#[test]
fn props_read_and_write_front_matter() {
    let lib = library(&[("周报", "本周")]);
    std::fs::write(lib.join("笔记.md"), "---\n# 读书\ntitle: 三体\n评分: \"5\"\n旧: x\ntags: 日记\n---\n\n正文\n").unwrap();
    let v = json(&lib, &["props", "笔记"]);
    let ps = v["properties"].as_array().unwrap();
    assert_eq!(ps[0], serde_json::json!({ "name": "title", "type": "text", "value": "三体" }));
    assert_eq!(ps[3], serde_json::json!({ "name": "tags", "type": "list", "value": ["日记"] }));
    ok(&lib, &["props", "笔记", "--set", "状态=在读", "--set", "截止=2026-12-20", "--add", "tags=科幻,小说", "--type", "评分=number", "--unset", "旧", "--rename", "title=书名"]);
    assert_eq!(std::fs::read_to_string(lib.join("笔记.md")).unwrap(),
        "---\n# 读书\n书名: 三体\n评分: 5\ntags:\n  - 日记\n  - 科幻\n  - 小说\n状态: 在读\n截止: 2026-12-20\n---\n\n正文\n");
    ok(&lib, &["props", "笔记", "--remove", "tags=日记", "--set", "评分=4.5"]);
    let v = json(&lib, &["props", "笔记"]);
    let get = |n: &str| v["properties"].as_array().unwrap().iter().find(|p| p["name"] == n).cloned().unwrap();
    assert_eq!(get("tags")["value"], serde_json::json!(["科幻", "小说"]));
    assert_eq!(get("评分"), serde_json::json!({ "name": "评分", "type": "number", "value": "4.5" }));
    assert_eq!(get("截止")["type"], "date");
    ok(&lib, &["props", "周报", "--set", "done=true"]);
    assert_eq!(json(&lib, &["props", "周报"])["properties"][0], serde_json::json!({ "name": "done", "type": "checkbox", "value": true }));
    ok(&lib, &["props", "笔记", "--yaml", ""]);
    assert_eq!(std::fs::read_to_string(lib.join("笔记.md")).unwrap(), "正文\n");
    assert!(!omn(&lib, &["props", "笔记", "--unset", "无"]).status.success());
}

#[test]
fn lock_and_unlock_docs_folders_and_library_root() {
    let lib = library(&[("Plan", PLAN)]);
    ok(&lib, &["mkdir", "Work"]);
    ok(&lib, &["new", "Spec", "--in", "Work"]);

    let dry = json(&lib, &["lock", "Plan", "--dry-run"]);
    assert_eq!(dry["committed"], false);
    assert_ne!(json(&lib, &["info", "Plan"])["locked"], true);

    ok(&lib, &["lock", "Plan"]);
    assert_eq!(json(&lib, &["info", "Plan"])["locked"], true);
    let ls_plan = json(&lib, &["ls"]).as_array().unwrap().iter().find(|e| e["title"] == "Plan").cloned().unwrap();
    assert_eq!(ls_plan["locked"], true);

    let fail_set = omn(&lib, &["--json", "replace", "Plan#2", "--md", "Blocked edit"]);
    assert!(!fail_set.status.success());
    let err_json: serde_json::Value = serde_json::from_slice(&fail_set.stderr).unwrap();
    assert_eq!(err_json["error"]["code"], "locked");

    let fail_rm = omn(&lib, &["rm", "Plan"]);
    assert!(!fail_rm.status.success());
    assert!(String::from_utf8_lossy(&fail_rm.stderr).starts_with("error[locked]"));

    ok(&lib, &["unlock", "Plan"]);
    assert_ne!(json(&lib, &["info", "Plan"])["locked"], true);
    ok(&lib, &["replace", "Plan#2", "--md", "Updated edit"]);
    assert!(ok(&lib, &["read", "Plan"]).contains("Updated edit"));

    ok(&lib, &["lock", "Work"]);
    let spec_info = json(&lib, &["info", "Work/Spec"]);
    assert_eq!(spec_info["locked"], true);
    assert_eq!(spec_info["locked_by"], "folder");
    let fail_new = omn(&lib, &["new", "Blocked", "--in", "Work"]);
    assert!(!fail_new.status.success());
    assert!(String::from_utf8_lossy(&fail_new.stderr).starts_with("error[locked]"));
    ok(&lib, &["unlock", "Work"]);
    ok(&lib, &["new", "Inside", "--in", "Work"]);

    ok(&lib, &["lock", "."]);
    let fail_root = omn(&lib, &["new", "RootBlocked"]);
    assert!(!fail_root.status.success());
    assert!(String::from_utf8_lossy(&fail_root.stderr).starts_with("error[locked]"));
    ok(&lib, &["unlock", "."]);
    ok(&lib, &["new", "RootAllowed"]);
}

#[test]
fn cli_blocks_lists_table_cell_todos_and_locked_insert_emits_no_stdout() {
    let lib = TestDir::inside("ohmynotes-cli-test", "lib");
    let mut store = Store::open_at(lib.to_path_buf()).unwrap();
    let doc = fdl_core::docxml::parse(
        "<title>Checklist</title><p>Intro</p><table><tr><td><checkbox done=\"false\">Cell task open</checkbox></td><td><checkbox done=\"true\">Cell task done</checkbox></td></tr></table>",
    ).unwrap();
    store.create_from(&doc).unwrap();
    let undone = json(&lib, &["blocks", "Checklist", "--kind", "todo", "--undone"]);
    let arr = undone["blocks"].as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["text"], "Cell task open");
    assert_eq!(arr[0]["row"], 1);
    assert_eq!(arr[0]["col"], 1);

    let done = json(&lib, &["blocks", "Checklist", "--kind", "todo", "--done"]);
    let darr = done["blocks"].as_array().unwrap();
    assert_eq!(darr.len(), 1);
    assert_eq!(darr[0]["text"], "Cell task done");
    assert_eq!(darr[0]["col"], 2);

    ok(&lib, &["lock", "Checklist"]);
    let res = omn(&lib, &["insert", "Checklist", "--after", "#1", "--md", "Blocked line"]);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(!res.status.success());
    assert!(res.stdout.is_empty(), "expected empty stdout on locked failure, got: {:?}", String::from_utf8_lossy(&res.stdout));
    assert!(stderr.starts_with("error[locked]"), "expected error[locked], got: {stderr:?}");

    let secret = store.create_from(&Document {
        title: RichText::plain("SecretDoc"),
        blocks: fdl_core::paste::markdown_to_blocks("Top secret text", Default::default()),
        ..Default::default()
    }).unwrap();
    store.encrypt_doc(&secret, "StrongPass#2026", fdl_core::doc_crypto::KdfParams { m_kib: 16 * 1024, t_cost: 2, p_cost: 1 }).unwrap();
    let info = json(&lib, &["info", "SecretDoc"]);
    assert_eq!(info["encrypted"], true);
    assert_eq!(info["title"], "SecretDoc");
    let read_locked = omn(&lib, &["read", "SecretDoc"]);
    assert!(!read_locked.status.success());
    assert!(String::from_utf8_lossy(&read_locked.stderr).starts_with("error[encrypted]"));
}
