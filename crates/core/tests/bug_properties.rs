use fdl_core::clipper::extract::extract_document;
use fdl_core::clipper::url::{is_forbidden_ip, resolve_url, validate_fetch_url};
use fdl_core::clipper::{ClipMode, ClipOptions};
use fdl_core::docxml;
use fdl_core::editor::core::{Core, Pos, Selection};
use fdl_core::find::{PlainMatcher, find_in, find_re_into, compile};
use fdl_core::lang;
use fdl_core::local_backup::{
    BACKUP_PREFIX, BACKUP_SUFFIX, BackupSpaceInput, BackupSpaceMeta, BackupTrigger,
    LocalBackupManifest, LocalRestoreOptions, MANIFEST_FILE, MANIFEST_KIND, SCHEMA_VERSION,
    backup_filename_for, create_backup_from, is_backup_filename, list_backups, prune_backups,
    restore_backup_into,
};
use fdl_core::model::{Block, BlockKind, Marks};
use fdl_core::paste::{self, Off};
use fdl_core::remote::gdrive::{GoogleDriveClient, parse_drive_id_or_url};
use fdl_core::remote::storage_sync::{GoogleDriveConfig, OAuthTokenSet, SecretStore};
use fdl_core::table::{
    Base, Doc as TableDoc, FieldOpts, FieldType, SelectOption, Value, ViewKind,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }

    fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn pick<'a, T>(&mut self, slice: &'a [T]) -> &'a T {
        &slice[self.gen_range(slice.len())]
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("omn-bug-props-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn type_like_view(c: &mut Core, s: &str) {
    for ch in s.chars() {
        let t = ch.to_string();
        if c.pair_before(&t) {
            c.markdown_inline_shortcut();
            continue;
        }
        c.insert_text(&t);
        c.smart_typed(&t);
        c.calc_typed(&t);
        c.pair_typed(&t);
        if t == " " {
            let _ = c.markdown_block_shortcut() || c.markdown_divider();
        } else if t == "-" {
            c.markdown_divider();
        }
        c.markdown_inline_shortcut();
    }
}

fn bs_like_view(c: &mut Core) {
    if !c.unpair_backspace() {
        c.backspace();
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn write_raw_store_zip(path: &Path, entries: &[(&str, &[u8], u32)]) {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for &(name, data, ext_attr) in entries {
        let offset = out.len() as u32;
        let name_b = name.as_bytes();
        let c = crc32(data);
        let sz = data.len() as u32;

        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&c.to_le_bytes());
        out.extend_from_slice(&sz.to_le_bytes());
        out.extend_from_slice(&sz.to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&c.to_le_bytes());
        central.extend_from_slice(&sz.to_le_bytes());
        central.extend_from_slice(&sz.to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&ext_attr.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    std::fs::write(path, out).unwrap();
}

#[test]
fn prop_auto_pair_consecutive_quotes_backticks_and_fences() {
    let mut rng = Rng::new(0xCAE0_1DC0_0000_0001);
    let quotes = ['`', '"', '\''];
    let prefixes = ["", " ", "x", "abc ", "(", "[", "中文 ", "a.", "123", "`", "\"", "'"];
    let suffixes = ["", " ", " x", ")", "]", ".", ",", "。", "!", "word", "`", "``", "\"", "'", "'''"];
    let fence_langs = ["", "rs", "rust", "py", "python", "js", "ts", "md", "bash", "json", "sql", "go"];

    for trial in 0..300 {
        let q = *rng.pick(&quotes);
        let auto_pair = rng.gen_bool();
        let pref = *rng.pick(&prefixes);
        let suff = *rng.pick(&suffixes);
        let doc = docxml::parse("<title>T</title><p></p>").unwrap();
        let mut c = Core::new(doc);
        c.typing.auto_pair = auto_pair;
        c.typing.smart_punct = false;
        c.typing.md_shortcuts = false;
        let b = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        c.insert_text(&format!("{pref}{suff}"));
        c.sel = Selection::caret(Pos::new(b, pref.len()));

        let before_q_count = c.text_of(b).unwrap().text.chars().filter(|&ch| ch == q).count();
        let leading_q_after = suff.chars().take_while(|&ch| ch == q).count();
        let caret0 = c.sel.head.offset;

        let triple = format!("{q}{q}{q}");
        type_like_view(&mut c, &triple);

        let after_text = c.text_of(b).unwrap().text.clone();
        let after_q_count = after_text.chars().filter(|&ch| ch == q).count();
        let net_added = after_q_count - before_q_count;
        let expected_added = if auto_pair {
            3 - leading_q_after.min(3)
        } else {
            3
        };
        assert_eq!(
            net_added, expected_added,
            "trial {trial}: stray quote on triple {q} (auto_pair={auto_pair}, pref={pref:?}, suff={suff:?}, after={after_text:?})"
        );
        assert!(net_added <= 3, "trial {trial}: net_added={net_added} exceeded 3");
        assert_eq!(c.sel.head.offset, caret0 + 3, "trial {trial}: caret drift");

        if auto_pair && leading_q_after == 0 {
            bs_like_view(&mut c);
            let after_bs = c.text_of(b).unwrap().text.clone();
            assert_eq!(
                after_bs.chars().filter(|&ch| ch == q).count(),
                before_q_count + 2,
                "trial {trial}: backspace after triple {q} must delete only 1 quote"
            );
        }
    }

    for trial in 0..120 {
        let lang_tok = *rng.pick(&fence_langs);
        let smart_punct = rng.gen_bool();
        let auto_pair = rng.gen_bool();
        let doc = docxml::parse("<title>T</title><p></p>").unwrap();
        let mut c = Core::new(doc);
        c.typing.auto_pair = auto_pair;
        c.typing.smart_punct = smart_punct;
        c.typing.md_shortcuts = true;
        let b = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, &format!("```{lang_tok} "));
        assert!(
            matches!(c.kind_of(b), Some(BlockKind::Code { .. })),
            "trial {trial}: triple backtick fence failed (lang={lang_tok:?}, auto_pair={auto_pair}, smart_punct={smart_punct})"
        );
        assert_eq!(c.text_of(b).unwrap().text, "", "trial {trial}: code block must start empty");
    }

    let pairs = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\''), ('`', '`')];
    for trial in 0..150 {
        let &(open, close) = rng.pick(&pairs);
        let words = ["hello", "world", "alpha", "beta", "code_123", "中文内容"];
        let text = format!("{} {} {}", rng.pick(&words), rng.pick(&words), rng.pick(&words));
        let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())).collect();
        let i1 = rng.gen_range(bounds.len() - 1);
        let i2 = i1 + 1 + rng.gen_range(bounds.len() - 1 - i1);
        let (s, e) = (bounds[i1], bounds[i2]);
        let selected = text[s..e].to_string();

        let doc = docxml::parse("<title>T</title><p></p>").unwrap();
        let mut c = Core::new(doc);
        c.typing.auto_pair = true;
        let b = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        c.insert_text(&text);
        c.sel = Selection { anchor: Pos::new(b, s), head: Pos::new(b, e) };

        assert!(c.pair_before(&open.to_string()), "trial {trial}: wrap failed");
        let wrapped = c.text_of(b).unwrap().text.clone();
        let olen = open.len_utf8();
        assert_eq!(c.sel.anchor.offset, s + olen);
        assert_eq!(c.sel.head.offset, e + olen);
        assert_eq!(&wrapped[s + olen..e + olen], selected);
        assert_eq!(wrapped[s..].chars().next(), Some(open));
        assert_eq!(wrapped[e + olen..].chars().next(), Some(close));
    }

    for trial in 0..100 {
        let q = *rng.pick(&quotes);
        let doc = docxml::parse("<title>T</title><p></p>").unwrap();
        let mut c = Core::new(doc);
        c.typing.auto_pair = true;
        c.typing.smart_punct = false;
        let b = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        type_like_view(&mut c, &q.to_string());
        assert_eq!(c.text_of(b).unwrap().text, format!("{q}{q}"), "trial {trial}: single quote must auto-pair");
        bs_like_view(&mut c);
        assert_eq!(c.text_of(b).unwrap().text, "", "trial {trial}: unpair_backspace must remove empty pair");
    }
}

#[test]
fn prop_paste_fidelity_and_mark_untoggle() {
    let mut rng = Rng::new(0x9560_8492_D7E5_0002);
    let tokens = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "文档段落", "code_var"];
    let html_langs = ["rust", "python", "javascript", "bash", "json", "sql", "markdown"];

    for trial in 0..180 {
        let lead = *rng.pick(&tokens);
        let code_line = format!("let {} = {};", rng.pick(&tokens), rng.gen_range(100));
        let trail = *rng.pick(&tokens);
        let lang_slug = *rng.pick(&html_langs);
        let html = format!(
            "<div><p>{lead}</p><pre><code class=\"language-{lang_slug}\">{code_line}</code></pre><p>{trail}</p></div>"
        );
        let blocks = paste::html_to_blocks(&html);
        let joined: String = blocks
            .iter()
            .map(|b| b.text.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains(lead), "trial {trial}: HTML paste dropped leading text {lead:?} in {joined:?}");
        assert!(joined.contains(&code_line), "trial {trial}: HTML paste dropped code body {code_line:?} in {joined:?}");
        assert!(joined.contains(trail), "trial {trial}: HTML paste dropped trailing text {trail:?} in {joined:?}");
        let detected_hint = paste::html_code_lang(&format!("<pre><code class=\"language-{lang_slug}\">{code_line}</code></pre>"));
        assert!(detected_hint.is_some(), "trial {trial}: html_code_lang missed language-{lang_slug}");

        let md = format!("# {lead}\n\n```{lang_slug}\n{code_line}\n```\n\n{trail}\n");
        let md_blocks = paste::markdown_to_blocks(&md, Off::default());
        assert!(md_blocks.len() >= 3, "trial {trial}: markdown paste lost blocks: {md_blocks:?}");
        let md_joined: String = md_blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(md_joined.contains(lead) && md_joined.contains(&code_line) && md_joined.contains(trail));
    }

    type MarkAccessor = (fn(&Marks) -> bool, fn(&mut Marks, bool));
    let mark_ops: [MarkAccessor; 5] = [
        (|m| m.bold, |m, v| m.bold = v),
        (|m| m.italic, |m, v| m.italic = v),
        (|m| m.underline, |m, v| m.underline = v),
        (|m| m.strike, |m, v| m.strike = v),
        (|m| m.code, |m, v| m.code = v),
    ];

    for trial in 0..200 {
        let p1 = format!("{} {}", rng.pick(&tokens), rng.pick(&tokens));
        let p2 = format!("{} {}", rng.pick(&tokens), rng.pick(&tokens));
        let xml = format!("<title>Doc</title><p>{p1}</p><pre lang=\"Rust\"><code>fn main() {{}}</code></pre><p>{p2}</p>");
        let doc = docxml::parse(&xml).unwrap();
        let mut c = Core::new(doc);
        let b0 = c.doc.blocks[0].id;
        let b2 = c.doc.blocks[2].id;
        let &(get, set) = rng.pick(&mark_ops);

        if rng.gen_bool() {
            c.select_all();
        } else {
            let len0 = c.len_of(b0);
            let len2 = c.len_of(b2);
            c.sel = Selection { anchor: Pos::new(b0, 0), head: Pos::new(b2, len2) };
            if rng.gen_bool() && len0 > 1 {
                c.sel = Selection { anchor: Pos::new(b0, 0), head: Pos::new(b0, len0) };
            }
        }

        let plain_before = c.doc.plain_text();
        let doc_before = c.doc.clone();
        assert!(!c.mark_active(get), "trial {trial}: mark started unexpectedly active");

        c.toggle_mark(get, set);
        assert!(c.mark_active(get), "trial {trial}: toggle_mark ON must make mark_active true");
        assert_eq!(c.doc.plain_text(), plain_before, "trial {trial}: toggle_mark altered plain text");

        c.toggle_mark(get, set);
        assert!(!c.mark_active(get), "trial {trial}: second toggle_mark must cleanly untoggle mark");
        assert_eq!(c.doc.plain_text(), plain_before, "trial {trial}: untoggle altered plain text");

        assert!(c.undo());
        assert!(c.undo());
        assert_eq!(c.doc.plain_text(), doc_before.plain_text(), "trial {trial}: undo after toggles diverged");
    }
}

#[test]
fn prop_lang_resolution_and_tightened_bash_detection() {
    let mut rng = Rng::new(0x0B14_275A_7747_0003);

    for &(name, token, aliases) in lang::LANGS {
        assert_eq!(lang::exact(name), Some(name));
        assert_eq!(lang::exact(token), Some(name));
        assert_eq!(lang::to_token(name), token);
        assert_eq!(lang::from_token(token), name);
        let resolved_tok = lang::resolve(token);
        assert_eq!(lang::resolve(resolved_tok), resolved_tok);
        for &alias in aliases {
            assert_eq!(lang::exact(alias), Some(name), "alias {alias} -> {name}");
        }
    }

    let alphabet = [
        "a", "b", "c", "p", "y", "r", "s", "t", "j", "m", "d", " ", "-", "_", "+", "#",
        "SQL", "Rust", "PY", "TS", "MD", "shell", "Shell", "cpp", "C++", "中", "123",
    ];
    for trial in 0..250 {
        let n = rng.gen_range(6);
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(rng.pick(&alphabet));
        }
        let r1 = lang::resolve(&s);
        let r2 = lang::resolve(r1);
        assert_eq!(r1, r2, "trial {trial}: resolve not idempotent for {s:?} -> {r1:?} -> {r2:?}");
        assert!(
            lang::LANGS.iter().any(|(name, ..)| *name == r1),
            "trial {trial}: resolve({s:?}) returned unknown lang {r1:?}"
        );
    }

    let tier2_ambiguous = [
        "ping", "zip", "dig", "tar", "cargo", "node", "helm", "bun", "uv", "brew", "apt", "poetry", "ninja", "az",
    ];
    let prose_tails = [
        "is a great tool for everyday work",
        "was mentioned in our meeting notes today",
        "ships with defaults that everyone likes",
        "in the harbor arrived before sunrise",
        "can be found on the shelf upstairs",
        "and friends walked to the park",
    ];
    for trial in 0..200 {
        let lead = *rng.pick(&tier2_ambiguous);
        let tail = *rng.pick(&prose_tails);
        let sentence = format!("{lead} {tail}.");
        let det = lang::detect(&sentence);
        assert_ne!(
            det,
            Some("Bash"),
            "trial {trial}: plain English prose starting with Tier-2 word misdetected as Bash: {sentence:?}"
        );
    }

    let real_bash_snippets = [
        "echo hello > out.txt",
        "cat access.log | grep 404 | wc -l",
        "#!/usr/bin/env bash\nset -euo pipefail\necho ok",
        "cargo build --release && cargo test --locked",
        "tar -xzf archive.tar.gz -C /tmp/out",
        "brew install ripgrep && rg foo src/",
        "export PATH=\"$HOME/bin:$PATH\"\nfor f in *.md; do echo \"$f\"; done",
    ];
    for snippet in real_bash_snippets {
        assert_eq!(
            lang::detect(snippet),
            Some("Bash"),
            "genuine shell snippet not detected as Bash: {snippet:?}"
        );
    }

    let detect_atoms = [
        "fn ", "let ", "def ", "class ", "SELECT ", "FROM ", "{", "}", ";", "\n", "=>",
        "echo ", " > ", " | ", "# ", "```", "<html>", "import ", "package ", "x = 1",
    ];
    for trial in 0..200 {
        let len = 1 + rng.gen_range(12);
        let mut snippet = String::new();
        for _ in 0..len {
            snippet.push_str(rng.pick(&detect_atoms));
        }
        if let Some(d) = lang::detect(&snippet) {
            assert!(
                lang::LANGS.iter().any(|(name, ..)| *name == d),
                "trial {trial}: detect returned non-canonical lang {d:?}"
            );
        }
    }
}

#[test]
fn prop_table_two_way_backlinks_empty_defaults_and_views() {
    let mut rng = Rng::new(0xDA43_1FC0_0000_0004);
    let view_kinds = [ViewKind::Grid, ViewKind::Kanban, ViewKind::Calendar, ViewKind::Gantt, ViewKind::Form];

    for trial in 0..120 {
        let mut d = TableDoc::new(Base::blank_seeded(0, (trial as u64) + 1));
        let tasks = d.base.tables[0].id;
        let projects = d.add_table("Projects");
        let single_link = rng.gen_bool();
        let extra_projects = 1 + rng.gen_range(4);
        d.add_records(projects, None, extra_projects, &[]);
        let proj_ids: Vec<_> = d.base.table(projects).unwrap().records.iter().map(|r| r.id).collect();

        let link = d
            .add_field(
                tasks,
                None,
                "Project",
                FieldType::Link,
                FieldOpts {
                    link_table: Some(projects),
                    back: Some(0),
                    single: single_link,
                    ..Default::default()
                },
            )
            .unwrap();
        let back = d.base.table(tasks).unwrap().field(link).unwrap().opts.back.unwrap();
        let status = d
            .add_field(
                tasks,
                None,
                "Status",
                FieldType::SingleSelect,
                FieldOpts {
                    options: vec![
                        SelectOption { id: 101, name: "Todo".into(), color: 0 },
                        SelectOption { id: 102, name: "Done".into(), color: 1 },
                    ],
                    default: "Todo".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let note = d
            .add_field(
                tasks,
                None,
                "Note",
                FieldType::Text,
                FieldOpts { default: "DefaultNote".into(), ..Default::default() },
            )
            .unwrap();

        let before = d.base.clone();
        let target_count = 1 + rng.gen_range(proj_ids.len().min(3));
        let mut targets = Vec::new();
        for _ in 0..target_count {
            let pid = *rng.pick(&proj_ids);
            if !targets.contains(&pid) {
                targets.push(pid);
            }
        }
        let override_empty_status = rng.gen_bool();
        let override_empty_note = rng.gen_bool();
        let mut with = vec![(link, Value::Links(targets.clone()))];
        if override_empty_status {
            with.push((status, Value::Empty));
        }
        if override_empty_note {
            with.push((note, Value::Empty));
        }

        let batch_n = 1 + rng.gen_range(3);
        let added = d.add_records(tasks, None, batch_n, &with);
        assert_eq!(added.len(), batch_n);

        let expected_links = if single_link && targets.len() > 1 {
            vec![*targets.last().unwrap()]
        } else {
            targets.clone()
        };

        let t_tasks = d.base.table(tasks).unwrap();
        let t_projects = d.base.table(projects).unwrap();
        for &rid in &added {
            let rec = t_tasks.record(rid).unwrap();
            assert_eq!(rec.get(link), &Value::Links(expected_links.clone()), "trial {trial}: forward links mismatch");
            if override_empty_status {
                assert_eq!(rec.get(status), &Value::Empty, "trial {trial}: explicit Empty status override was clobbered by default");
            } else {
                assert_eq!(rec.get(status), &Value::Select(vec![101]), "trial {trial}: default status missing");
            }
            if override_empty_note {
                assert_eq!(rec.get(note), &Value::Empty, "trial {trial}: explicit Empty note override was clobbered by default");
            } else {
                assert_eq!(rec.get(note), &Value::Text("DefaultNote".into()));
            }
        }

        for &pid in &proj_ids {
            let back_val = t_projects.record(pid).unwrap().get(back);
            let back_ids: Vec<_> = match back_val {
                Value::Links(l) => l.clone(),
                _ => vec![],
            };
            let uniq: HashSet<_> = back_ids.iter().copied().collect();
            assert_eq!(uniq.len(), back_ids.len(), "trial {trial}: duplicate back-links on project {pid:?}");
            if expected_links.contains(&pid) {
                for &rid in &added {
                    assert!(back_ids.contains(&rid), "trial {trial}: missing back-link {rid:?} on project {pid:?}");
                }
            } else {
                for &rid in &added {
                    assert!(!back_ids.contains(&rid), "trial {trial}: spurious back-link {rid:?} on project {pid:?}");
                }
            }
        }

        assert!(d.undo(), "trial {trial}: undo after add_records failed");
        assert_eq!(d.base.tables.len(), before.tables.len());
        for (after_t, before_t) in d.base.tables.iter().zip(before.tables.iter()) {
            assert_eq!(after_t.records, before_t.records, "trial {trial}: undo did not restore table records identically");
            assert_eq!(after_t.fields, before_t.fields, "trial {trial}: undo altered fields");
        }

        let kind = *rng.pick(&view_kinds);
        let vid = d.add_view(tasks, kind, "").unwrap();
        let names: Vec<String> = d.base.table(tasks).unwrap().views.iter().map(|v| v.name.clone()).collect();
        let uniq_names: HashSet<_> = names.iter().collect();
        assert_eq!(uniq_names.len(), names.len(), "trial {trial}: duplicate view names after add_view({kind:?})");
        assert!(d.edit_view_joined(tasks, vid, |v| { v.name = format!("View-{trial}"); }));
        assert_eq!(d.base.table(tasks).unwrap().view(vid).unwrap().name, format!("View-{trial}"));
    }
}

#[test]
fn prop_clipper_ssrf_dom_depth_and_file_url_security() {
    let mut rng = Rng::new(0xABFD_7040_0000_0005);

    for trial in 0..350 {
        let kind = trial % 14;
        let b = rng.gen_range(256) as u8;
        let c = rng.gen_range(256) as u8;
        let d = rng.gen_range(256) as u8;
        let url = match kind {
            0 => format!("http://127.{b}.{c}.{d}/secret"),
            1 => format!("http://10.{b}.{c}.{d}/internal"),
            2 => format!("http://172.{}.{c}.{d}/api", 16 + rng.gen_range(16)),
            3 => format!("http://192.168.{c}.{d}/admin"),
            4 => format!("http://169.254.{c}.{d}/latest/meta-data/"),
            5 => format!("http://100.{}.{c}.{d}/cgnat", 64 + rng.gen_range(64)),
            6 => format!("http://0.{b}.{c}.{d}/zero"),
            7 => format!("http://{}.{b}.{c}.{d}/reserved", 240 + rng.gen_range(16)),
            8 => format!("http://[::ffff:127.{b}.{c}.{d}]/mapped"),
            9 => format!("http://[64:ff9b::10.{b}.{c}.{d}]/nat64"),
            10 => format!("http://[fc{:02x}:{:04x}::1]/ula", rng.gen_range(256), rng.gen_range(65536)),
            11 => format!("http://[fe80::{:x}]/ll", 1 + rng.gen_range(65535)),
            12 => {
                let ip_u32 = u32::from(Ipv4Addr::new(127, b, c, d));
                if rng.gen_bool() {
                    format!("http://{ip_u32}/dec")
                } else {
                    format!("http://0x{ip_u32:08x}/hex")
                }
            }
            _ => {
                let bad_hosts = [
                    "http://localhost/x",
                    "https://a.b.localhost/x",
                    "http://box.local/x",
                    "http://svc.internal/x",
                    "http://node.localdomain/x",
                    "http://user:pass@example.com/x",
                    "file:///etc/passwd",
                    "javascript:alert(1)",
                    "gopher://127.0.0.1:6379/_INFO",
                    "http://0177.0.0.1/",
                    "http://127.1/",
                    "http://[2002:7f00:0001::1]/",
                    "http://[2001:0::1]/",
                ];
                (*rng.pick(&bad_hosts)).to_string()
            }
        };
        assert!(
            validate_fetch_url(&url, false).is_err(),
            "trial {trial}: SSRF/unsafe URL was NOT blocked: {url}"
        );
    }

    for trial in 0..150 {
        let a = *rng.pick(&[1u8, 8, 9, 93, 151, 185, 203]);
        let b = if a == 203 { 10 } else { 1 + rng.gen_range(200) as u8 };
        let c = 1 + rng.gen_range(200) as u8;
        let d = 1 + rng.gen_range(250) as u8;
        let ip = Ipv4Addr::new(a, b, c, d);
        if !is_forbidden_ip(IpAddr::V4(ip)) {
            let url = format!("https://{ip}/article/{trial}");
            assert!(validate_fetch_url(&url, false).is_ok(), "trial {trial}: valid public IP rejected: {url}");
        }
        let v6_priv = IpAddr::V6(Ipv6Addr::new(0xfd00 + (rng.gen_range(256) as u16), 0, 0, 0, 0, 0, 0, 1));
        assert!(is_forbidden_ip(v6_priv));
    }

    let base = "https://example.com/blog/2026/post.html";
    for bad_rel in [
        "file:///etc/passwd",
        "FILE:///etc/hosts",
        "javascript:alert(1)",
        "JavaScript:void(0)",
        "vbscript:msgbox(1)",
        "blob:https://example.com/123",
        "about:blank",
        "http://example.com/\r\nbad",
    ] {
        assert!(resolve_url(base, bad_rel).is_none(), "resolve_url must reject unsafe rel: {bad_rel}");
    }

    fn collect_img_srcs(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            if let BlockKind::Image { src, .. } = &b.kind {
                out.push(src.clone());
            }
            collect_img_srcs(&b.children, out);
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    collect_img_srcs(&cell.blocks, out);
                }
            }
        }
    }

    for trial in 0..25 {
        let depth = 180 + rng.gen_range(350);
        let mut html = String::with_capacity(depth * 12 + 512);
        html.push_str("<!doctype html><html><head><title>Deep</title></head><body><article>");
        html.push_str("<img src=\"file:///etc/passwd\"><img src=\"javascript:alert(1)\"><img src=\"data:image/svg+xml;base64,PHN2Zz4=\">");
        html.push_str("<img src=\"https://example.com/ok.png\">");
        for _ in 0..depth {
            html.push_str("<div>");
        }
        html.push_str("<p>Deep leaf paragraph content for clipper extraction test.</p>");
        for _ in 0..depth {
            html.push_str("</div>");
        }
        html.push_str("</article></body></html>");

        let mode = match trial % 3 {
            0 => ClipMode::Article,
            1 => ClipMode::FullPage,
            _ => ClipMode::Bookmark,
        };
        let opts = ClipOptions { mode, ..Default::default() };
        let (doc, _meta) = extract_document(&html, base, &opts, 1_700_000_000);
        assert!(!doc.blocks.is_empty(), "trial {trial}: extract_document returned empty blocks");
        let mut srcs = Vec::new();
        collect_img_srcs(&doc.blocks, &mut srcs);
        for src in srcs {
            let l = src.trim().to_ascii_lowercase();
            assert!(
                !l.starts_with("file:") && !l.starts_with("javascript:") && !l.starts_with("data:image/svg"),
                "trial {trial}: unsafe image src survived sanitization: {src}"
            );
        }
    }
}

struct MockReq {
    method: String,
    target: String,
    body: Vec<u8>,
}

impl MockReq {
    fn path(&self) -> &str {
        self.target.split_once('?').map_or(self.target.as_str(), |(p, _)| p)
    }

    fn query(&self) -> &str {
        self.target.split_once('?').map_or("", |(_, q)| q)
    }
}

struct MiniHttpServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MiniHttpServer {
    fn start<F>(handler: F) -> Self
    where
        F: Fn(MockReq) -> (u16, Vec<u8>) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        if let Some(req) = read_req(&mut stream) {
                            let (status, body) = handler(req);
                            let reason = match status {
                                200 => "OK",
                                204 => "No Content",
                                403 => "Forbidden",
                                _ => "Not Found",
                            };
                            let head = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(&body);
                            let _ = stream.flush();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MiniHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.base_url.trim_start_matches("http://"));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_req(stream: &mut TcpStream) -> Option<MockReq> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut content_len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 {
            break;
        }
        let t = h.trim();
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(MockReq { method, target, body })
}

#[test]
fn prop_gdrive_url_parsing_config_and_cyclic_bfs() {
    let mut rng = Rng::new(0xC592_D2B0_0000_0006);
    let id_chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

    for trial in 0..250 {
        let len = 6 + rng.gen_range(24);
        let mut id = String::with_capacity(len);
        for _ in 0..len {
            id.push(id_chars[rng.gen_range(id_chars.len())] as char);
        }
        let url = match trial % 7 {
            0 => format!("https://drive.google.com/drive/folders/{id}?usp=sharing"),
            1 => format!("https://drive.google.com/drive/u/2/folders/{id}#top"),
            2 => format!("https://drive.google.com/drive/team-drives/{id}"),
            3 => format!("https://drive.google.com/file/d/{id}/view?usp=drive_link"),
            4 => format!("https://docs.google.com/open?foo=1&id={id}&bar=2"),
            5 => format!("drive.google.com/drive/folders/{id}"),
            _ => format!("  {id}  "),
        };
        assert_eq!(parse_drive_id_or_url(&url).as_deref(), Some(id.as_str()), "trial {trial}: failed to parse {url}");
    }

    for bad in [
        "",
        "   ",
        "https://evil.example.com/drive/folders/0ADrive123",
        "https://drive.google.com/drive/folders/",
        "https://drive.google.com/drive/folders/bad%2Fid",
        "https://drive.google.com/drive/my-drive",
        "../escape",
        "id with spaces",
        "id?query=1",
    ] {
        assert_eq!(parse_drive_id_or_url(bad), None, "expected None for {bad:?}");
    }

    for trial in 0..150 {
        let use_app_data = rng.gen_bool();
        let has_drive = rng.gen_bool();
        let has_folder = rng.gen_bool();
        let has_path = rng.gen_bool();
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            remote_path: if has_path { format!("sub-{trial}/notes") } else { String::new() },
            use_app_data,
            account_email: String::new(),
            root_folder_id: if has_folder { format!("fld_{trial}") } else { String::new() },
            drive_id: if has_drive { format!("0ADrv_{trial}") } else { String::new() },
            drive_name: String::new(),
            folder_name: String::new(),
        };
        assert!(cfg.validate().is_ok());
        if use_app_data {
            assert!(cfg.effective_drive_id().is_none());
            assert!(cfg.effective_root_folder_id().is_none());
            assert!(!cfg.is_shared_drive());
            assert!(!cfg.has_explicit_folder());
        } else {
            assert_eq!(cfg.is_shared_drive(), has_drive);
            assert_eq!(cfg.has_explicit_folder(), has_folder);
            if !has_path {
                if !has_drive && !has_folder {
                    assert_eq!(cfg.normalized_remote_path(), "OhMyNotes");
                } else {
                    assert_eq!(cfg.normalized_remote_path(), "");
                }
            }
        }
    }

    for bad_cfg in [
        GoogleDriveConfig { remote_path: "../evil".into(), ..Default::default() },
        GoogleDriveConfig { remote_path: "a\\b".into(), ..Default::default() },
        GoogleDriveConfig { drive_id: "bad/id".into(), ..Default::default() },
        GoogleDriveConfig { root_folder_id: "bad?id".into(), ..Default::default() },
    ] {
        assert!(bad_cfg.validate().is_err(), "expected invalid config: {bad_cfg:?}");
    }

    for trial in 0..16 {
        let shared = rng.gen_bool();
        let folder_n = 2 + rng.gen_range(8);
        let root_id = if shared { format!("0ADrive_{trial}") } else { format!("root_{trial}") };
        let mut children_by_parent: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        let mut expected_keys: BTreeSet<String> = BTreeSet::new();
        let mut folder_paths: Vec<(String, String)> = vec![(root_id.clone(), String::new())];

        for i in 1..=folder_n {
            let fid = format!("dir_{i}");
            let name = format!("d{i}");
            let (pid, ppath) = folder_paths[rng.gen_range(folder_paths.len())].clone();
            let my_path = if ppath.is_empty() { name.clone() } else { format!("{ppath}/{name}") };
            children_by_parent.entry(pid.clone()).or_default().push(serde_json::json!({
                "id": fid,
                "name": name,
                "mimeType": "application/vnd.google-apps.folder",
                "parents": [pid],
            }));
            folder_paths.push((fid.clone(), my_path.clone()));

            let file_id = format!("file_{i}");
            let fname = format!("n{i}.md");
            children_by_parent.entry(fid.clone()).or_default().push(serde_json::json!({
                "id": file_id,
                "name": fname,
                "mimeType": "text/markdown",
                "size": "12",
                "modifiedTime": "2026-12-20T10:00:00Z",
                "md5Checksum": format!("md5_{i}"),
                "parents": [fid],
            }));
            expected_keys.insert(format!("{my_path}/{fname}"));
        }

        let cycle_from = folder_paths[folder_paths.len() - 1].0.clone();
        let cycle_target = folder_paths[1].0.clone();
        children_by_parent.entry(cycle_from.clone()).or_default().push(serde_json::json!({
            "id": cycle_target,
            "name": "d1",
            "mimeType": "application/vnd.google-apps.folder",
            "parents": [root_id],
        }));
        children_by_parent.entry(cycle_from.clone()).or_default().push(serde_json::json!({
            "id": cycle_from,
            "name": "self_loop",
            "mimeType": "application/vnd.google-apps.folder",
            "parents": [cycle_from],
        }));

        let list_calls = Arc::new(AtomicUsize::new(0));
        let delete_403s = Arc::new(AtomicUsize::new(0));
        let patch_trashed = Arc::new(AtomicUsize::new(0));
        let graph = Arc::new(children_by_parent);
        let expected_drive = shared.then(|| root_id.clone());
        let lc = list_calls.clone();
        let d403 = delete_403s.clone();
        let pt = patch_trashed.clone();

        let server = MiniHttpServer::start(move |req| {
            let q = req.query();
            let decoded = paste::percent_decode_str(&q.replace('+', " "));
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                lc.fetch_add(1, Ordering::SeqCst);
                assert!(q.contains("supportsAllDrives=true"), "missing supportsAllDrives: {q}");
                assert!(q.contains("includeItemsFromAllDrives=true"), "missing includeItemsFromAllDrives: {q}");
                if let Some(ref did) = expected_drive {
                    assert!(q.contains("corpora=drive"), "missing corpora=drive: {q}");
                    assert!(q.contains(&format!("driveId={did}")), "missing driveId={did}: {q}");
                } else {
                    assert!(!q.contains("corpora=drive"), "unexpected corpora=drive: {q}");
                }
                let mut files = Vec::new();
                for (pid, kids) in graph.iter() {
                    if decoded.contains(&format!("'{pid}' in parents")) {
                        files.extend(kids.iter().cloned());
                    }
                }
                let body = serde_json::to_vec(&serde_json::json!({ "files": files })).unwrap();
                return (200, body);
            }
            if req.method == "DELETE" && req.path().starts_with("/drive/v3/files/") {
                assert!(q.contains("supportsAllDrives=true"), "DELETE missing supportsAllDrives: {q}");
                d403.fetch_add(1, Ordering::SeqCst);
                return (403, br#"{"error":{"code":403,"message":"insufficientFilePermissions"}}"#.to_vec());
            }
            if req.method == "PATCH" && req.path().starts_with("/drive/v3/files/") {
                assert!(q.contains("supportsAllDrives=true"), "PATCH trash missing supportsAllDrives: {q}");
                let s = String::from_utf8_lossy(&req.body);
                assert!(s.contains("\"trashed\":true"), "PATCH body missing trashed:true: {s}");
                pt.fetch_add(1, Ordering::SeqCst);
                return (200, br#"{"id":"file_1","trashed":true}"#.to_vec());
            }
            (404, br#"{"error":{"message":"not found"}}"#.to_vec())
        });

        let secrets = SecretStore::memory();
        secrets
            .set_oauth_tokens(
                "gd-prop",
                &OAuthTokenSet {
                    access_token: "tok".into(),
                    refresh_token: "ref".into(),
                    expires_at: fdl_core::time::now() + 3600,
                    token_type: "Bearer".into(),
                    scope: "https://www.googleapis.com/auth/drive.file".into(),
                },
            )
            .unwrap();
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            remote_path: String::new(),
            use_app_data: false,
            root_folder_id: if shared { String::new() } else { root_id.clone() },
            drive_id: if shared { root_id.clone() } else { String::new() },
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-prop", cfg, secrets)
            .unwrap()
            .with_base_urls(&server.base_url, &server.base_url, format!("{}/token", server.base_url));

        let objs = client.list_objects().unwrap();
        let got_keys: BTreeSet<String> = objs.iter().map(|o| o.key.clone()).collect();
        assert_eq!(got_keys, expected_keys, "trial {trial}: cyclic BFS keys mismatch");
        assert!(
            list_calls.load(Ordering::SeqCst) <= folder_n + 1,
            "trial {trial}: BFS exceeded |V| queries"
        );

        let first_key = expected_keys.iter().next().unwrap();
        client.delete_object(first_key).unwrap();
        assert_eq!(delete_403s.load(Ordering::SeqCst), 1);
        assert_eq!(patch_trashed.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn prop_local_backup_retention_containment_zipslip_and_restore() {
    let mut rng = Rng::new(0x34E2_68D0_0000_0007);

    for trial in 0..20 {
        let dir = TempDir::new("prune");
        let backup_dir = dir.join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();

        let n_valid = rng.gen_range(10);
        let n_corrupt = rng.gen_range(3);
        let n_unrelated = 1 + rng.gen_range(3);

        let mut expected_valid: Vec<(u64, String)> = Vec::new();
        for i in 0..n_valid {
            let ts = 1_700_000_000 + (rng.gen_range(500) as u64);
            let name = backup_filename_for(ts, (i as u32) + 1);
            assert!(is_backup_filename(&name));
            let manifest = LocalBackupManifest {
                schema_version: SCHEMA_VERSION,
                kind: MANIFEST_KIND.into(),
                app_version: "0.0.5".into(),
                created_at: ts,
                trigger: if rng.gen_bool() { BackupTrigger::Auto } else { BackupTrigger::Manual },
                platform: "macos".into(),
                spaces: vec![],
                config_files: vec!["config/settings/preferences.json".into()],
                total_files: 1,
                total_bytes: 2,
            };
            let mb = serde_json::to_vec(&manifest).unwrap();
            write_raw_store_zip(
                &backup_dir.join(&name),
                &[(MANIFEST_FILE, &mb, 0), ("config/settings/preferences.json", b"{}", 0)],
            );
            expected_valid.push((ts, name));
        }

        let mut corrupt_names = Vec::new();
        for i in 0..n_corrupt {
            let cname = format!("{BACKUP_PREFIX}20250101-00000{i}-corrupt{BACKUP_SUFFIX}");
            std::fs::write(backup_dir.join(&cname), b"not a zip archive").unwrap();
            corrupt_names.push(cname);
        }

        let mut unrelated_names = Vec::new();
        for i in 0..n_unrelated {
            let uname = format!("unrelated-{i}.zip");
            std::fs::write(backup_dir.join(&uname), b"keep me").unwrap();
            unrelated_names.push(uname);
        }

        assert!(prune_backups(&backup_dir, None).unwrap().is_empty(), "trial {trial}: None must not prune");
        assert!(prune_backups(&backup_dir, Some(0)).unwrap().is_empty(), "trial {trial}: Some(0) must not prune");

        let keep_k = 1 + rng.gen_range(7);
        let pruned = prune_backups(&backup_dir, Some(keep_k)).unwrap();
        let expected_del = n_valid.saturating_sub(keep_k);
        assert_eq!(pruned.len(), expected_del, "trial {trial}: unexpected prune count (n={n_valid}, k={keep_k})");

        let after_valid: Vec<_> = list_backups(&backup_dir)
            .unwrap()
            .into_iter()
            .filter(|e| e.valid)
            .collect();
        assert_eq!(after_valid.len(), n_valid.min(keep_k), "trial {trial}: remaining valid count mismatch");

        if !pruned.is_empty() && !after_valid.is_empty() {
            let ts_of = |name: &str| expected_valid.iter().find(|(_, n)| n == name).unwrap().0;
            let max_deleted_ts = pruned.iter().map(|n| ts_of(n)).max().unwrap();
            let min_kept_ts = after_valid.iter().map(|e| e.created_at).min().unwrap();
            assert!(
                max_deleted_ts <= min_kept_ts,
                "trial {trial}: deleted newer archive (ts={max_deleted_ts}) while keeping older (ts={min_kept_ts})"
            );
        }

        for cname in &corrupt_names {
            assert!(backup_dir.join(cname).exists(), "trial {trial}: corrupt backup {cname} was deleted");
        }
        for uname in &unrelated_names {
            assert!(backup_dir.join(uname).exists(), "trial {trial}: unrelated file {uname} was deleted");
        }
    }

    for trial in 0..10 {
        let dir = TempDir::new("contain-restore");
        let space = dir.join("Space");
        let nested_backup_dir = if rng.gen_bool() {
            space.join("backups")
        } else {
            space.join("nested").join("deep-backups")
        };
        let settings_dir = dir.join("settings");
        let folders_file = dir.join("folders.json");
        std::fs::create_dir_all(&nested_backup_dir).unwrap();
        std::fs::create_dir_all(&settings_dir).unwrap();
        std::fs::write(nested_backup_dir.join("sentinel-inside-backup.md"), "NEVER_ARCHIVE_ME").unwrap();

        let note_count = 1 + rng.gen_range(4);
        let mut expected_notes = BTreeMap::new();
        for i in 0..note_count {
            let rel = format!("sub{}/note-{i}.md", i % 2);
            let full = space.join(&rel);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            let body = format!("content-{trial}-{i}-{}", rng.next_u64());
            std::fs::write(&full, &body).unwrap();
            expected_notes.insert(rel, body);
        }

        let db_path = space.join("table.sqlite");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT)", []).unwrap();
            conn.execute("INSERT INTO t (id, v) VALUES (1, ?1)", [format!("snap-{trial}")]).unwrap();
        }

        let spaces = vec![BackupSpaceInput {
            key: format!("sp-{trial}"),
            name: "Work".into(),
            path: space.clone(),
        }];
        std::fs::write(settings_dir.join("preferences.json"), r#"{"language":"en"}"#).unwrap();
        let folders_json = serde_json::json!({
            "folders": [{ "key": format!("sp-{trial}"), "name": "Work", "path": space.to_string_lossy() }]
        });
        std::fs::write(&folders_file, serde_json::to_vec(&folders_json).unwrap()).unwrap();

        let r1 = create_backup_from(
            &nested_backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();
        let r2 = create_backup_from(
            &nested_backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Auto,
            None,
            "0.0.5",
        )
        .unwrap();
        assert_eq!(r1.file_count, r2.file_count, "trial {trial}: recursion guard leaked previous backup archive");

        std::fs::write(space.join("stale-extra.md"), "stale").unwrap();
        std::fs::write(space.join("table.sqlite-wal"), b"corrupt-wal").unwrap();
        std::fs::write(space.join("table.sqlite-shm"), b"corrupt-shm").unwrap();
        std::fs::write(space.join("sub0/note-0.md"), "mutated").unwrap();

        let restore_parent = dir.join("relocated-parent");
        let report = restore_backup_into(
            &r2.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &restore_parent,
            None,
            Some(&nested_backup_dir),
            LocalRestoreOptions { restore_config: true, create_safety_backup: false },
            "0.0.5",
        )
        .unwrap();
        assert_eq!(report.spaces.len(), 1);
        assert!(!report.spaces[0].relocated);
        let restored_root = &report.spaces[0].restored_path;
        for (rel, body) in &expected_notes {
            assert_eq!(std::fs::read_to_string(restored_root.join(rel)).unwrap(), *body);
        }
        assert!(!restored_root.join("stale-extra.md").exists(), "trial {trial}: stale file not cleaned");
        assert!(!restored_root.join("table.sqlite-wal").exists(), "trial {trial}: stale WAL sidecar survived");
        assert!(!restored_root.join("table.sqlite-shm").exists(), "trial {trial}: stale SHM sidecar survived");
        assert!(nested_backup_dir.join("sentinel-inside-backup.md").exists(), "trial {trial}: nested backup_dir deleted on restore");
        let conn = rusqlite::Connection::open(restored_root.join("table.sqlite")).unwrap();
        let db_val: String = conn.query_row("SELECT v FROM t WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(db_val, format!("snap-{trial}"));

        let ext_dir = dir.join("ext-bak");
        let vanished = dir.join("other-machine");
        let space2 = vanished.join("Space2");
        std::fs::create_dir_all(&space2).unwrap();
        let body2 = format!("cross-machine-body-{trial}");
        std::fs::write(space2.join("a.md"), &body2).unwrap();
        let sp2 = vec![BackupSpaceInput {
            key: format!("cm-{trial}"),
            name: "Portable".into(),
            path: space2.clone(),
        }];
        let folders2 = dir.join("folders2.json");
        let folders2_json = serde_json::json!({
            "folders": [{ "key": format!("cm-{trial}"), "name": "Portable", "path": space2.to_string_lossy() }]
        });
        std::fs::write(&folders2, serde_json::to_vec(&folders2_json).unwrap()).unwrap();
        let rep = create_backup_from(
            &ext_dir,
            &sp2,
            &settings_dir,
            &folders2,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();
        std::fs::remove_dir_all(&vanished).unwrap();
        let reloc_report = restore_backup_into(
            &rep.path,
            &settings_dir,
            &folders2,
            &[],
            &restore_parent,
            None,
            Some(&ext_dir),
            LocalRestoreOptions { restore_config: true, create_safety_backup: false },
            "0.0.5",
        )
        .unwrap();
        assert_eq!(reloc_report.spaces.len(), 1);
        assert!(reloc_report.spaces[0].relocated, "trial {trial}: expected cross-machine relocation");
        assert!(
            reloc_report.spaces[0].restored_path.starts_with(&restore_parent),
            "trial {trial}: relocated path {:?} outside {:?}",
            reloc_report.spaces[0].restored_path,
            restore_parent
        );
        assert_eq!(
            std::fs::read_to_string(reloc_report.spaces[0].restored_path.join("a.md")).unwrap(),
            body2
        );
        assert!(reloc_report.folders_restored);
        let rewritten: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&folders2).unwrap()).unwrap();
        assert_eq!(
            rewritten["folders"][0]["path"].as_str(),
            Some(reloc_report.spaces[0].restored_path.to_string_lossy().as_ref()),
            "trial {trial}: folders.json path was not rewritten to relocated destination"
        );
    }

    let evil_dir = TempDir::new("zipslip");
    let target_space = evil_dir.join("space");
    let settings = evil_dir.join("settings");
    let folders = evil_dir.join("folders.json");
    let fallback = evil_dir.join("fallback");
    let base_manifest = |prefix: &str| {
        serde_json::to_vec(&LocalBackupManifest {
            schema_version: SCHEMA_VERSION,
            kind: MANIFEST_KIND.into(),
            app_version: "0.0.5".into(),
            created_at: 100,
            trigger: BackupTrigger::Manual,
            platform: "macos".into(),
            spaces: vec![BackupSpaceMeta {
                index: 0,
                key: "k".into(),
                name: "S".into(),
                original_path: target_space.clone(),
                archive_prefix: prefix.into(),
                file_count: 1,
                total_bytes: 3,
            }],
            config_files: vec![],
            total_files: 1,
            total_bytes: 3,
        })
        .unwrap()
    };

    let bad_entry_paths = [
        "../escape.md",
        "spaces/0/../../escape.md",
        "/etc/passwd",
        "\\windows\\system32\\evil",
        "C:\\evil.txt",
        "C:rel.txt",
        "spaces/0/a\0b.md",
        "spaces/0/./dot.md",
        "spaces/0//double.md",
    ];
    for (idx, bad_path) in bad_entry_paths.iter().enumerate() {
        let zip_p = evil_dir.join(&format!("evil-entry-{idx}.zip"));
        let mb = base_manifest("spaces/0");
        write_raw_store_zip(&zip_p, &[(MANIFEST_FILE, &mb, 0), (bad_path, b"bad", 0)]);
        assert!(
            restore_backup_into(
                &zip_p,
                &settings,
                &folders,
                &[],
                &fallback,
                None,
                None,
                LocalRestoreOptions { restore_config: false, create_safety_backup: false },
                "0.0.5",
            )
            .is_err(),
            "zip-slip path was NOT rejected: {bad_path:?}"
        );
    }

    let sym_zip = evil_dir.join("evil-symlink.zip");
    let mb = base_manifest("spaces/0");
    write_raw_store_zip(&sym_zip, &[(MANIFEST_FILE, &mb, 0), ("spaces/0/link.md", b"/etc/passwd", 0o120777 << 16)]);
    assert!(
        restore_backup_into(
            &sym_zip,
            &settings,
            &folders,
            &[],
            &fallback,
            None,
            None,
            LocalRestoreOptions { restore_config: false, create_safety_backup: false },
            "0.0.5",
        )
        .is_err(),
        "symlink entry in backup zip was NOT rejected"
    );

    for (idx, bad_prefix) in ["", "config", "config/settings", "../spaces/0", "spaces/0/nested", "spaces/"].iter().enumerate() {
        let zip_p = evil_dir.join(&format!("evil-prefix-{idx}.zip"));
        let mb = base_manifest(bad_prefix);
        write_raw_store_zip(&zip_p, &[(MANIFEST_FILE, &mb, 0), ("spaces/0/ok.md", b"ok!", 0)]);
        assert!(
            restore_backup_into(
                &zip_p,
                &settings,
                &folders,
                &[],
                &fallback,
                None,
                None,
                LocalRestoreOptions { restore_config: false, create_safety_backup: false },
                "0.0.5",
            )
            .is_err(),
            "invalid manifest archive_prefix was NOT rejected: {bad_prefix:?}"
        );
    }
}

#[test]
fn prop_find_plain_and_regex_match_char_boundaries_and_order() {
    let mut rng = Rng::new(0xF1AD_51CE_0000_0008);
    let pieces = ["abc", "ABC", "needle", "你好世界", "foo_bar", "123", " ", "\n", "é", "🧪"];

    for trial in 0..200 {
        let mut s = String::new();
        for _ in 0..(4 + rng.gen_range(20)) {
            s.push_str(rng.pick(&pieces));
        }
        let rt = fdl_core::model::RichText::plain(s.clone());
        let q = *rng.pick(&["abc", "needle", "你好", "foo", "é", "123", "nonexistent"]);

        let hits = find_in(&rt, q);
        let mut pm = PlainMatcher::new(q);
        let mut into = Vec::new();
        pm.find_into(&rt, 10_000, &mut into);
        assert_eq!(hits, into, "trial {trial}: find_in vs PlainMatcher mismatch");

        for w in hits.windows(2) {
            assert!(w[0].end <= w[1].start, "trial {trial}: overlapping or unsorted plain matches");
        }
        for r in &hits {
            assert!(r.start < r.end && r.end <= s.len());
            assert!(s.is_char_boundary(r.start) && s.is_char_boundary(r.end));
        }

        if let Ok(Some(re)) = compile(q) {
            let mut re_hits = Vec::new();
            find_re_into(&rt, &re, 10_000, &mut re_hits);
            for r in &re_hits {
                assert!(r.start <= r.end && r.end <= s.len());
                assert!(s.is_char_boundary(r.start) && s.is_char_boundary(r.end));
            }
        }
    }
}
