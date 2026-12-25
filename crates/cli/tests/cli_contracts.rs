use fdl_core::store::Store;
use fdl_core::vfs::TestDir;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn isolated_library(name: &str) -> TestDir {
    let dir = TestDir::inside(&format!("omn-cli-contract-{name}"), "lib");
    let _ = Store::open_at(dir.to_path_buf()).unwrap();
    dir
}

fn run_omn(lib: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_HOME", lib)
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .env_remove("OH_MY_NOTE_HOME")
        .env_remove("OH_MY_NOTES_FOLDERS")
        .env_remove("OH_MY_NOTE_FOLDERS")
        .arg("--library")
        .arg(lib)
        .args(args)
        .output()
        .unwrap()
}

fn run_ok(lib: &Path, args: &[&str]) -> String {
    let out = run_omn(lib, args);
    assert!(
        out.status.success(),
        "omn {args:?} failed (code {:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run_json(lib: &Path, args: &[&str]) -> Value {
    let mut full = vec!["--json"];
    full.extend_from_slice(args);
    let text = run_ok(lib, &full);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON for {args:?}: {e}\n{text}"))
}

fn assert_error_envelope(out: &Output, expected_exit: i32, expected_codes: &[&str]) -> Value {
    assert_eq!(out.status.code(), Some(expected_exit), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty(), "failing --json command leaked stdout: {}", String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
    let v: Value = serde_json::from_str(stderr.trim()).unwrap_or_else(|e| panic!("stderr is not valid JSON error envelope: {e}\n{stderr}"));
    let err = v.get("error").and_then(Value::as_object).expect("top-level `error` object");
    assert_eq!(v.as_object().unwrap().len(), 1, "unexpected extra top-level keys: {v}");
    let code = err.get("code").and_then(Value::as_str).expect("error.code string");
    let message = err.get("message").and_then(Value::as_str).expect("error.message string");
    assert!(!message.is_empty(), "error.message must be non-empty");
    assert!(err.contains_key("hint"), "error.hint key must be present: {v}");
    assert!(err["hint"].is_null() || err["hint"].is_string(), "error.hint must be string or null: {v}");
    assert!(expected_codes.contains(&code), "expected one of {expected_codes:?}, got {code:?} in {v}");
    v
}

#[test]
fn version_and_help_contracts() {
    let lib = isolated_library("version-help");
    let want = format!("omn {}", env!("CARGO_PKG_VERSION"));
    assert_eq!(run_ok(&lib, &["--version"]).trim(), want);
    assert_eq!(run_ok(&lib, &["version"]).trim(), want);

    let root_help = run_ok(&lib, &["help"]);
    assert!(root_help.contains("ls") && root_help.contains("read") && root_help.contains("find"), "{root_help}");
    assert!(root_help.contains("positional argument"), "{root_help}");
    for cmd in ["ls", "new", "read", "insert", "replace", "delete", "find", "comment", "comments", "history", "restore"] {
        let h = run_ok(&lib, &["help", cmd]);
        assert!(!h.trim().is_empty(), "empty help for {cmd}");
    }
    let board_help = run_ok(&lib, &["help", "board"]);
    assert!(board_help.contains("edge-to-edge"), "{board_help}");
    let sync_help = run_ok(&lib, &["help", "sync"]);
    assert!(sync_help.contains("[--account ID]"), "{sync_help}");
    let run_help = run_ok(&lib, &["help", "run"]);
    assert!(run_help.contains("interface Library") && run_help.contains("interface Doc"), "{run_help}");
    assert!(run_help.contains("historyRetentionDays") && !run_help.contains("deleteVersions"), "{run_help}");
    let js_help = run_ok(&lib, &["run", "-e", "help('settings')"]);
    assert!(js_help.contains("historyRetentionDays") && !js_help.contains("deleteVersions"), "{js_help}");
}

#[test]
fn write_read_search_comment_and_history_json_contracts() {
    let lib = isolated_library("crud");

    let empty = run_json(&lib, &["ls"]);
    assert_eq!(empty, json!([]));

    let created = run_json(&lib, &["new", "Contract Plan", "--md", "# Goals\nShip contracts.\n\n- [ ] verify cli"]);
    assert_eq!(created["committed"], json!(true));
    assert_eq!(created["path"], json!("Contract Plan.xml"));
    assert!(created["changes"].as_array().is_some_and(|a| !a.is_empty()));
    assert!(lib.join("Contract Plan.xml").is_file());

    let listed = run_json(&lib, &["ls"]);
    let items = listed.as_array().expect("ls --json array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["path"], json!("Contract Plan.xml"));
    assert_eq!(items[0]["title"], json!("Contract Plan"));
    assert_eq!(items[0]["kind"], json!("doc"));

    let read = run_json(&lib, &["read", "Contract Plan"]);
    assert_eq!(read["path"], json!("Contract Plan.xml"));
    assert_eq!(read["title"], json!("Contract Plan"));
    assert!(read["rev"].as_str().is_some_and(|r| !r.is_empty()));
    assert!(read["text"].as_str().is_some_and(|t| t.contains("Ship contracts.")));

    let inserted = run_json(&lib, &["insert", "Contract Plan", "--md", "## Added\nUniqueContractNeedle42"]);
    assert_eq!(inserted["committed"], json!(true));
    assert!(inserted["inserted"].as_array().is_some_and(|a| a.len() == 2));
    assert!(inserted["changes"].as_array().is_some_and(|a| !a.is_empty()));

    let before_dry = std::fs::read(lib.join("Contract Plan.xml")).unwrap();
    let dry = run_json(&lib, &["insert", "Contract Plan", "--md", "NeverWritten", "--dry-run"]);
    assert_eq!(dry["committed"], json!(false));
    assert_eq!(std::fs::read(lib.join("Contract Plan.xml")).unwrap(), before_dry);

    let found = run_json(&lib, &["find", "UniqueContractNeedle42"]);
    assert_eq!(found["total"], json!(1));
    let results = found["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["path"], json!("Contract Plan.xml"));
    assert!(results[0]["hits"].as_array().is_some_and(|h| h.len() == 1 && h[0]["ref"].is_string()));

    let added_comment = run_json(&lib, &["comment", "Contract Plan#1", "Review this goal", "--author", "Auditor"]);
    assert_eq!(added_comment["committed"], json!(true));
    let thread = &added_comment["added"];
    let cid = thread["id"].as_str().expect("comment id").to_string();
    assert_eq!(thread["status"], json!("open"));
    assert_eq!(thread["author"], json!("Auditor"));
    assert!(thread["refs"].as_array().is_some_and(|r| !r.is_empty()));
    assert!(thread["replies"].as_array().is_some_and(|r| r.len() == 1 && r[0]["text"] == json!("Review this goal")));

    let replied = run_json(&lib, &["comment", "reply", "Contract Plan", &cid, "Looks good", "--author", "Reviewer"]);
    assert_eq!(replied["committed"], json!(true));

    let solved = run_json(&lib, &["comment", "solve", "Contract Plan", &cid, "--author", "Reviewer"]);
    assert_eq!(solved["committed"], json!(true));

    let open_comments = run_json(&lib, &["comments", "Contract Plan"]);
    assert_eq!(open_comments["comments"].as_array().unwrap().len(), 0);
    let all_comments = run_json(&lib, &["comments", "Contract Plan", "--status", "all"]);
    let all_list = all_comments["comments"].as_array().unwrap();
    assert_eq!(all_list.len(), 1);
    assert_eq!(all_list[0]["status"], json!("solved"));
    assert_eq!(all_list[0]["solved_by"], json!("Reviewer"));
    assert!(all_list[0]["solved_at"].is_string());
    assert_eq!(all_list[0]["replies"].as_array().unwrap().len(), 2);

    let saved_ver = run_json(&lib, &["history", "save", "Contract Plan", "--label", "baseline"]);
    assert_eq!(saved_ver["committed"], json!(true));
    assert_eq!(saved_ver["save_version"], json!(true));

    let _ = run_json(&lib, &["insert", "Contract Plan", "--md", "PostBaselineLine"]);
    let hist = run_json(&lib, &["history", "Contract Plan"]);
    assert_eq!(hist["path"], json!("Contract Plan.xml"));
    let versions = hist["versions"].as_array().expect("versions array");
    assert!(!versions.is_empty(), "expected saved version in {hist}");
    let baseline = versions.iter().find(|v| v["label"] == json!("baseline")).expect("labeled baseline version");
    let ver_name = baseline["name"].as_str().or_else(|| baseline["version"].as_str()).expect("version identifier");

    let restored = run_json(&lib, &["restore", "Contract Plan", ver_name]);
    assert_eq!(restored["committed"], json!(true));
    let after_restore = run_json(&lib, &["read", "Contract Plan"]);
    assert!(!after_restore["text"].as_str().unwrap().contains("PostBaselineLine"));
    assert!(after_restore["text"].as_str().unwrap().contains("UniqueContractNeedle42"));
}

#[test]
fn error_envelope_json_schema_and_exit_code_contracts() {
    let lib = isolated_library("errors");
    let _ = run_json(&lib, &["new", "Doc", "--md", "# One\nBody"]);

    assert_error_envelope(&run_omn(&lib, &["--json", "read", "NoSuchDocument"]), 3, &["not_found"]);
    assert_error_envelope(&run_omn(&lib, &["--format=json", "read", "NoSuchDocument"]), 3, &["not_found"]);
    assert_error_envelope(&run_omn(&lib, &["--format", "json", "read", "NoSuchDocument"]), 3, &["not_found"]);

    let stale_ref = assert_error_envelope(&run_omn(&lib, &["--json", "delete", "Doc#999"]), 3, &["stale_ref", "bad_ref"]);
    assert!(stale_ref["error"]["hint"].as_str().unwrap_or("").contains("re-read") && stale_ref["error"]["hint"].as_str().unwrap_or("").contains("re-apply"));
    assert_error_envelope(&run_omn(&lib, &["--json", "not-a-real-command"]), 2, &["usage"]);
    assert_error_envelope(&run_omn(&lib, &["--json", "insert", "Doc"]), 2, &["usage"]);
    assert_error_envelope(&run_omn(&lib, &["--json", "call", "ls", "{not valid json"]), 2, &["bad_args"]);
    assert_error_envelope(&run_omn(&lib, &["--json", "batch", "[]"]), 2, &["bad_args"]);
    let stale_rev = assert_error_envelope(&run_omn(&lib, &["--json", "insert", "Doc", "--md", "x", "--expect-rev", "bogus-rev"]), 4, &["stale_rev"]);
    assert!(stale_rev["error"]["hint"].as_str().unwrap_or("").contains("re-read") && stale_rev["error"]["hint"].as_str().unwrap_or("").contains("re-apply"));
    assert_error_envelope(&run_omn(&lib, &["--json", "comment", "Doc#1", ""]), 2, &["bad_args"]);
}

#[test]
fn mcp_jsonrpc_protocol_and_error_contracts() {
    let lib = isolated_library("mcp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_HOME", lib.as_os_str())
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .env_remove("OH_MY_NOTE_HOME")
        .env_remove("OH_MY_NOTES_FOLDERS")
        .env_remove("OH_MY_NOTE_FOLDERS")
        .args(["mcp", "--library"])
        .arg(lib.as_os_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let stdin = child.stdin.as_mut().unwrap();
        let reqs = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "codex"}}}).to_string(),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}).to_string(),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "omn", "arguments": {"args": ["mcp"]}}}).to_string(),
            json!({"jsonrpc": "2.0", "id": 4, "method": "unknown/method", "params": {}}).to_string(),
            "{not-valid-json".to_string(),
        ];
        for line in reqs {
            writeln!(stdin, "{line}").unwrap();
        }
    }

    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "mcp exited {:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 5, "expected 5 JSON-RPC replies: {lines:?}");

    assert_eq!(lines[0]["jsonrpc"], json!("2.0"));
    assert_eq!(lines[0]["id"], json!(1));
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], json!("omn"));
    assert_eq!(lines[0]["result"]["serverInfo"]["version"], json!(env!("CARGO_PKG_VERSION")));

    let tools = lines[1]["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(names.contains(&"omn") && names.contains(&"omn_run"), "{names:?}");

    assert_eq!(lines[2]["result"]["isError"], json!(true));
    assert!(lines[2]["result"]["content"][0]["text"].as_str().is_some_and(|t| t.contains("already serving")));

    assert_eq!(lines[3]["error"]["code"], json!(-32601));
    assert_eq!(lines[4]["error"]["code"], json!(-32700));

    let mut compat = Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_HOME", lib.as_os_str())
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .env_remove("OH_MY_NOTE_HOME")
        .env_remove("OH_MY_NOTES_FOLDERS")
        .env_remove("OH_MY_NOTE_FOLDERS")
        .args(["mcp", "--app", "--library"])
        .arg(lib.as_os_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        compat.stdin.as_mut().unwrap(),
        "{}",
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})
    ).unwrap();
    drop(compat.stdin.take());
    let compat_out = compat.wait_with_output().unwrap();
    assert!(compat_out.status.success(), "mcp --app failed: {}", String::from_utf8_lossy(&compat_out.stderr));
    let init: Value = serde_json::from_str(String::from_utf8(compat_out.stdout).unwrap().trim()).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], json!("omn"));

    let mut global_lib = Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .arg("--library")
        .arg(lib.as_os_str())
        .args(["mcp", "--app"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        global_lib.stdin.as_mut().unwrap(),
        "{}",
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "omn", "arguments": {"args": ["ls"]}}})
    ).unwrap();
    drop(global_lib.stdin.take());
    let global_out = global_lib.wait_with_output().unwrap();
    assert!(global_out.status.success(), "--library DIR mcp --app failed: {}", String::from_utf8_lossy(&global_out.stderr));
    let ls_reply: Value = serde_json::from_str(String::from_utf8(global_out.stdout).unwrap().trim()).unwrap();
    assert_eq!(ls_reply["result"]["isError"], json!(false));

    let other_lib = isolated_library("mcp-other");
    let _ = run_json(&other_lib, &["new", "OtherSecret", "--md", "secret"]);
    let mut pinned = Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .arg("--library")
        .arg(lib.as_os_str())
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = pinned.stdin.as_mut().unwrap();
        for req in [
            json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "omn", "arguments": {"args": ["--library", other_lib.to_string_lossy(), "ls"]}}}),
            json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": {"name": "omn", "arguments": {"args": [format!("--library={}", other_lib.display()), "ls"]}}}),
            json!({"jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": {"name": "omn", "arguments": {"args": ["--json", "mcp"]}}}),
        ] {
            writeln!(stdin, "{req}").unwrap();
        }
    }
    let pinned_out = pinned.wait_with_output().unwrap();
    assert!(pinned_out.status.success());
    let pinned_replies: Vec<Value> = String::from_utf8(pinned_out.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(pinned_replies.len(), 3);
    for reply in &pinned_replies[..2] {
        assert_eq!(reply["result"]["isError"], json!(true));
        let txt = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(txt.contains("--library cannot be overridden"), "unexpected reply: {txt}");
        assert!(!txt.contains("OtherSecret"), "leaked other library: {txt}");
    }
    assert_eq!(pinned_replies[2]["result"]["isError"], json!(true));
    assert!(pinned_replies[2]["result"]["content"][0]["text"].as_str().is_some_and(|t| t.contains("already serving")));

    let mcp_help = Command::new(env!("CARGO_BIN_EXE_omn"))
        .env("OH_MY_NOTES_NO_TELEMETRY", "1")
        .args(["mcp", "--help"])
        .output()
        .unwrap();
    assert!(mcp_help.status.success(), "mcp --help failed");
    assert!(String::from_utf8_lossy(&mcp_help.stdout).contains("MCP server"));
}

#[test]
fn documented_skill_and_guide_commands_resolve_in_help() {
    fn extract_cmds(text: &str, out: &mut std::collections::BTreeSet<String>) {
        for line in text.lines() {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i + 4 <= bytes.len() {
                let prev_ok = i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'`' | b'\'' | b'(' | b'"');
                if prev_ok && &bytes[i..i + 3] == b"omn" && bytes[i + 3].is_ascii_whitespace() {
                    let mut j = i + 3;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() { j += 1; }
                    let start = j;
                    while j < bytes.len() && (bytes[j].is_ascii_lowercase() || bytes[j].is_ascii_digit() || matches!(bytes[j], b'-' | b'|')) {
                        j += 1;
                    }
                    if j > start && bytes[start].is_ascii_lowercase() {
                        for tok in line[start..j].split('|') {
                            if !tok.is_empty() && !matches!(tok, "help" | "version" | "command" | "cmd") {
                                out.insert(tok.to_string());
                            }
                        }
                    }
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
    }

    let mut cmds = std::collections::BTreeSet::new();
    let lib = isolated_library("doc-cmds");
    for builtin in [
        "ls", "find", "read", "outline", "blocks", "new", "insert", "replace", "set", "delete",
        "move", "rename", "table", "board", "comments", "comment", "history", "restore", "folders", "run",
    ] {
        cmds.insert(builtin.to_string());
    }
    extract_cmds(oh_my_notes_cli::GUIDE, &mut cmds);
    let skill_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/oh-my-notes/SKILL.md");
    if skill_path.is_file() {
        let skill = std::fs::read_to_string(&skill_path).unwrap();
        extract_cmds(&skill, &mut cmds);
    }
    assert!(cmds.len() >= 20, "expected >= 20 documented omn commands, got {}: {cmds:?}", cmds.len());
    for cmd in &cmds {
        let help = run_ok(&lib, &["help", cmd]);
        assert!(!help.trim().is_empty(), "empty help output for documented command `omn {cmd}`");
    }
}
