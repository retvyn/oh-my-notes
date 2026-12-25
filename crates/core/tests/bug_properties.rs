use fdl_core::clipper::extract::extract_document;
use fdl_core::clipper::url::{is_forbidden_ip, resolve_url, validate_fetch_url};
use fdl_core::clipper::{ClipMode, ClipOptions};
use fdl_core::doc_crypto::{
    CryptoError, DocContext, FOLDER_MANIFEST_FILE, KdfParams, check_no_nested_vault,
    create_folder_vault, decrypt_bytes, decrypt_bytes_with_key,
    decrypt_folder_recursive_permanently, encrypt_bytes, encrypt_folder_recursive,
    find_enclosing_vault, inspect_envelope, is_encrypted_bytes, is_folder_encrypted,
    safe_search_text,
};
use fdl_core::docxml;
use fdl_core::docx_export::{DocxOptions, export_docx_bytes};
use fdl_core::editor::core::{Core, Pos, Selection, TITLE};
use fdl_core::epub_export::{EpubOptions, export_epub_bytes};
use fdl_core::find::{PlainMatcher, compile, find_in, find_re_into};
use fdl_core::lang;
use fdl_core::local_backup::{
    BACKUP_PREFIX, BACKUP_SUFFIX, BackupSpaceInput, BackupSpaceMeta, BackupTrigger,
    LocalBackupManifest, LocalRestoreOptions, MANIFEST_FILE, MANIFEST_KIND, SCHEMA_VERSION,
    backup_filename_for, create_backup_from, is_backup_filename, list_backups, prune_backups,
    restore_backup_into,
};
use fdl_core::mdz::{
    MDZ_FORMAT, MDZ_VERSION, MdzExportOptions, MdzManifest, export_mdz_bytes,
};
use fdl_core::model::{
    Block, BlockId, BlockKind, Document, Marks, RichText, Table as DocTable,
    TableCell as DocTableCell,
};
use fdl_core::paste::{self, Off};
use fdl_core::remote::gdrive::{GoogleDriveClient, parse_drive_id_or_url};
use fdl_core::remote::storage_sync::{GoogleDriveConfig, OAuthTokenSet, SecretStore};
use fdl_core::store::Store;
use fdl_core::table::ops::Dirty;
use fdl_core::table::sqlite as table_sqlite;
use fdl_core::table::{
    Base, Doc as TableDoc, FieldId, FieldOpts, FieldType, RecId, SelectOption, TableId, Value,
    ViewKind,
};
use fdl_core::zip_io::{ZipArchive, validate_safe_rel_path};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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

    let dom_seed = rng.next_u64();
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let mut rng = Rng::new(dom_seed);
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
        })
        .unwrap()
        .join()
        .unwrap();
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

type MockHandler = Box<dyn Fn(MockReq) -> (u16, Vec<u8>) + Send + Sync>;

struct MiniHttpServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handler: Arc<Mutex<MockHandler>>,
    handle: Option<JoinHandle<()>>,
}

impl MiniHttpServer {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let handler: Arc<Mutex<MockHandler>> = Arc::new(Mutex::new(Box::new(|_| {
            (404, br#"{"error":{"message":"unconfigured"}}"#.to_vec())
        })));
        let handler_bg = handler.clone();
        let handle = std::thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(mut stream) = incoming {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    if let Some(req) = read_req(&mut stream) {
                        let (status, body) = {
                            let guard = handler_bg.lock().unwrap_or_else(|e| e.into_inner());
                            guard(req)
                        };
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
            }
        });
        Self {
            base_url: format!("http://127.0.0.1:{port}"),
            stop,
            handler,
            handle: Some(handle),
        }
    }

    fn set_handler<F>(&self, f: F)
    where
        F: Fn(MockReq) -> (u16, Vec<u8>) + Send + Sync + 'static,
    {
        *self.handler.lock().unwrap_or_else(|e| e.into_inner()) = Box::new(f);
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

    let server = MiniHttpServer::start();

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

        server.set_handler(move |req| {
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

fn min_valid_kdf() -> KdfParams {
    KdfParams { m_kib: 16 * 1024, t_cost: 2, p_cost: 1 }
}

fn forge_envelope_header(envelope: &[u8], mutate: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let text = std::str::from_utf8(envelope).unwrap();
    let mut lines = text.splitn(3, '\n');
    let magic = lines.next().unwrap();
    let hdr_raw = lines.next().unwrap();
    let body = lines.next().unwrap();
    let mut hdr: serde_json::Value = serde_json::from_str(hdr_raw).unwrap();
    mutate(&mut hdr);
    format!("{magic}\n{}\n{body}", serde_json::to_string(&hdr).unwrap()).into_bytes()
}

#[test]
fn prop_doc_crypto_standalone_aad_binding_and_cross_note_swap_guard() {
    let mut rng = Rng::new(0xCE01_AAD0_0000_0009);
    let params = min_valid_kdf();
    let dirs = ["", "Private/", "Work/2026/", "中文目录/嵌套/"];
    let exts = ["md", "xml"];
    let payloads = [
        "",
        "plain ascii note body",
        "# 机密文档\n\n账户：alice@example.com 🚀\n",
        "<title>T</title><p>&lt;xml&gt; &amp; \"quotes\"</p>",
        "line1\nline2\twith\ttabs\nand emoji 👨‍👩‍👧‍👦",
    ];
    let passwords = [
        "correct-horse-1",
        "P@ssw0rd!中文",
        "x",
        "very-long-passphrase-with-symbols-#$%^&*()",
    ];

    for trial in 0..8 {
        let ext = *rng.pick(&exts);
        let dir_a = *rng.pick(&dirs);
        let dir_b = *rng.pick(&dirs);
        let doc_id_a = format!("doc-a-{trial}-{}", rng.next_u64() & 0xFFFF);
        let doc_id_b = format!("doc-b-{trial}-{}", (rng.next_u64() & 0xFFFF) + 1);
        assert_ne!(doc_id_a, doc_id_b);
        let rel_a = format!("{dir_a}note_a_{trial}.{ext}");
        let rel_b = format!("{dir_b}note_b_{trial}.{ext}");
        assert_ne!(rel_a, rel_b);
        let mut plaintext = (*rng.pick(&payloads)).as_bytes().to_vec();
        if rng.gen_bool() {
            plaintext.extend_from_slice(format!("\ntrial={trial}:{}", rng.next_u64()).as_bytes());
        }
        let pw = *rng.pick(&passwords);
        let ctx_a = DocContext::new(&doc_id_a, &rel_a, ext);
        let ctx_wrong_id = DocContext::new(&doc_id_b, &rel_a, ext);
        let ctx_wrong_rel = DocContext::new(&doc_id_a, &rel_b, ext);
        let ctx_both_wrong = DocContext::new(&doc_id_b, &rel_b, ext);
        let ctx_conflict_rel = DocContext::new(
            &doc_id_a,
            format!("{dir_a}note_a_{trial} (conflict 2026-12-25).{ext}"),
            ext,
        );

        let (sealed, key) = encrypt_bytes(&plaintext, pw, &ctx_a, params).unwrap();
        assert!(is_encrypted_bytes(&sealed));
        assert!(safe_search_text(&sealed).is_none());
        let info = inspect_envelope(&sealed).unwrap();
        assert_eq!((info.doc_id.as_str(), info.rel.as_str(), info.orig_ext.as_str()), (doc_id_a.as_str(), rel_a.as_str(), ext));

        let dec_pw = decrypt_bytes(&sealed, pw, Some(&ctx_a)).unwrap();
        assert_eq!(dec_pw.as_slice(), plaintext.as_slice(), "trial {trial}: password decrypt mismatch");
        let dec_key = decrypt_bytes_with_key(&sealed, &key, Some(&ctx_a)).unwrap();
        assert_eq!(dec_key.as_slice(), plaintext.as_slice(), "trial {trial}: cached-key decrypt mismatch");

        for (label, bad_ctx) in [
            ("wrong doc_id", &ctx_wrong_id),
            ("wrong rel", &ctx_wrong_rel),
            ("wrong doc_id & rel", &ctx_both_wrong),
            ("conflict rel without rebind", &ctx_conflict_rel),
        ] {
            assert!(
                matches!(
                    decrypt_bytes(&sealed, pw, Some(bad_ctx)),
                    Err(CryptoError::ContextMismatch { .. })
                ),
                "trial {trial}: decrypt_bytes accepted {label}"
            );
            assert!(
                matches!(
                    decrypt_bytes_with_key(&sealed, &key, Some(bad_ctx)),
                    Err(CryptoError::ContextMismatch { .. })
                ),
                "trial {trial}: decrypt_bytes_with_key accepted {label}"
            );
        }

        if trial < 2 {
            assert_eq!(
                decrypt_bytes(&sealed, &format!("{pw}-wrong"), Some(&ctx_a)),
                Err(CryptoError::WrongPassword)
            );
        }

        let forged_id = forge_envelope_header(&sealed, |h| {
            h["doc_id"] = serde_json::json!(doc_id_b);
        });
        assert!(
            matches!(
                decrypt_bytes_with_key(&forged_id, &key, Some(&ctx_wrong_id)),
                Err(CryptoError::TamperedOrCorrupted(_))
            ),
            "trial {trial}: forged header doc_id bypassed AEAD AAD"
        );

        let forged_rel = forge_envelope_header(&sealed, |h| {
            h["rel"] = serde_json::json!(rel_b);
        });
        assert!(
            matches!(
                decrypt_bytes_with_key(&forged_rel, &key, Some(&ctx_wrong_rel)),
                Err(CryptoError::TamperedOrCorrupted(_))
            ),
            "trial {trial}: forged header rel bypassed AEAD AAD"
        );

        let other_ext = if ext == "md" { "xml" } else { "md" };
        let forged_ext = forge_envelope_header(&sealed, |h| {
            h["orig_ext"] = serde_json::json!(other_ext);
        });
        assert!(
            matches!(
                decrypt_bytes_with_key(&forged_ext, &key, Some(&ctx_a)),
                Err(CryptoError::TamperedOrCorrupted(_))
            ),
            "trial {trial}: forged header orig_ext bypassed AEAD AAD"
        );

        let mut flipped = sealed.clone();
        let last_ct = flipped.len().saturating_sub(2);
        flipped[last_ct] = if flipped[last_ct] == b'A' { b'B' } else { b'A' };
        assert!(
            decrypt_bytes_with_key(&flipped, &key, Some(&ctx_a)).is_err(),
            "trial {trial}: tampered ciphertext decrypted"
        );
    }

    let dir = TempDir::new("ce1-store-swap");
    let mut store = Store::open_at(dir.0.clone()).unwrap();
    let doc_a = Document {
        title: RichText::plain("Alpha"),
        blocks: vec![Block::text("TOP_SECRET_ALPHA_PAYLOAD")],
        ..Default::default()
    };
    let doc_b = Document {
        title: RichText::plain("Beta"),
        blocks: vec![Block::text("ORDINARY_BETA_PAYLOAD")],
        ..Default::default()
    };
    let doc_c = Document {
        title: RichText::plain("Beta (conflict 2026-12-25)"),
        blocks: vec![Block::text("CONFLICT_NAMED_TARGET")],
        ..Default::default()
    };
    let id_a = store.create_from(&doc_a).unwrap();
    let id_b = store.create_from(&doc_b).unwrap();
    let id_c = store.create_from(&doc_c).unwrap();
    store.list();

    let pw = "store-swap-pass-42";
    store.encrypt_doc(&id_a, pw, params).unwrap();
    let path_a = store.file_path(&id_a).unwrap();
    let path_b = store.file_path(&id_b).unwrap();
    let path_c = store.file_path(&id_c).unwrap();
    let cipher_a = std::fs::read(&path_a).unwrap();
    std::fs::write(&path_b, &cipher_a).unwrap();
    std::fs::write(&path_c, &cipher_a).unwrap();
    store.lock_doc(&id_a);

    assert!(store.unlock_doc(&id_b, pw).is_err(), "cross-note swap onto normal doc must fail");
    assert!(store.load(&id_b).is_err(), "loading swapped doc B must fail");
    assert!(store.unlock_doc(&id_c, pw).is_err(), "cross-note swap onto conflict-named doc must fail");
    assert!(store.load(&id_c).is_err(), "loading swapped conflict-named doc C must fail");

    store.unlock_doc(&id_a, pw).unwrap();
    let loaded_a = store.load(&id_a).unwrap();
    assert!(loaded_a.plain_text().contains("TOP_SECRET_ALPHA_PAYLOAD"));
}

fn snapshot_tree_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(rd) = std::fs::read_dir(cur) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.is_file() {
                let rel = p.strip_prefix(base).unwrap().to_path_buf();
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn prop_folder_vault_non_nesting_and_preservation() {
    let mut rng = Rng::new(0xCE02_FA17_0000_000A);
    let params = min_valid_kdf();

    for trial in 0..4 {
        let dir = TempDir::new(&format!("ce2-tree-{trial}"));
        let root = dir.join("space");
        let depth = 3 + rng.gen_range(2);
        let mut chain = vec![root.clone()];
        let mut cur = root.clone();
        for lvl in 0..depth {
            cur = cur.join(format!("lvl_{lvl}_{}", rng.gen_range(100)));
            std::fs::create_dir_all(&cur).unwrap();
            chain.push(cur.clone());
        }
        let sibling = root.join(format!("sibling_{trial}"));
        std::fs::create_dir_all(&sibling).unwrap();

        let vault_idx = 1 + rng.gen_range(depth - 1);
        let vault_dir = chain[vault_idx].clone();
        let mut orig_plaintexts: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
        for (i, d) in chain.iter().enumerate() {
            let note = d.join(format!("note_{i}.md"));
            let body = format!("# Level {i} trial {trial} val={}\n", rng.next_u64()).into_bytes();
            std::fs::write(&note, &body).unwrap();
            if i >= vault_idx {
                orig_plaintexts.insert(note, body);
            }
        }
        let sib_note = sibling.join("sib.md");
        std::fs::write(&sib_note, format!("sibling-{trial}")).unwrap();

        let pw = format!("vault-pass-{trial}");
        let (rep, _fmk) =
            encrypt_folder_recursive(&vault_dir, &format!("vf-{trial}"), &pw, params).unwrap();
        assert_eq!(rep.processed_files.len(), orig_plaintexts.len());
        assert!(is_folder_encrypted(&vault_dir));
        for path in orig_plaintexts.keys() {
            assert!(is_encrypted_bytes(&std::fs::read(path).unwrap()));
        }

        let snap_before = snapshot_tree_files(&root);

        for anc in &chain[..vault_idx] {
            assert!(
                check_no_nested_vault(anc, Some(&root)).is_err(),
                "trial {trial}: ancestor {} passed check_no_nested_vault",
                anc.display()
            );
            assert!(
                create_folder_vault(anc, "anc-id", "other-pw", params).is_err(),
                "trial {trial}: ancestor {} allowed create_folder_vault",
                anc.display()
            );
            assert!(
                encrypt_folder_recursive(anc, "anc-id", "other-pw", params).is_err(),
                "trial {trial}: ancestor {} allowed encrypt_folder_recursive",
                anc.display()
            );
            assert!(!is_folder_encrypted(anc));
        }

        for desc in &chain[vault_idx + 1..] {
            assert!(
                check_no_nested_vault(desc, Some(&root)).is_err(),
                "trial {trial}: descendant {} passed check_no_nested_vault",
                desc.display()
            );
            assert!(
                create_folder_vault(desc, "desc-id", "other-pw", params).is_err(),
                "trial {trial}: descendant {} allowed create_folder_vault",
                desc.display()
            );
            assert!(
                encrypt_folder_recursive(desc, "desc-id", "other-pw", params).is_err(),
                "trial {trial}: descendant {} allowed encrypt_folder_recursive",
                desc.display()
            );
            assert!(!is_folder_encrypted(desc));
        }

        let snap_after = snapshot_tree_files(&root);
        assert_eq!(
            snap_after, snap_before,
            "trial {trial}: failed nested vault attempts modified existing vault or tree files"
        );

        let deepest_note = orig_plaintexts.keys().last().unwrap();
        assert_eq!(find_enclosing_vault(&root, deepest_note), Some(vault_dir.clone()));

        encrypt_folder_recursive(&sibling, &format!("sib-{trial}"), "sib-pass-1", params).unwrap();
        assert!(is_folder_encrypted(&sibling));
        assert_eq!(find_enclosing_vault(&root, &sib_note), Some(sibling.clone()));
        assert_eq!(find_enclosing_vault(&root, deepest_note), Some(vault_dir.clone()));

        decrypt_folder_recursive_permanently(&vault_dir, &pw).unwrap();
        assert!(!is_folder_encrypted(&vault_dir));
        for (path, expected) in &orig_plaintexts {
            assert_eq!(&std::fs::read(path).unwrap(), expected);
        }
    }

    let dir = TempDir::new("ce2-store-non-nesting");
    let mut store = Store::open_at(dir.0.clone()).unwrap();
    let outer = store.create_folder("Outer", None).unwrap();
    let mid = store.create_folder("Mid", Some(&outer)).unwrap();
    let inner = store.create_folder("Inner", Some(&mid)).unwrap();
    let mid_doc = store
        .create_from_in(
            &Document {
                title: RichText::plain("SecretMid"),
                blocks: vec![Block::text("PRESERVED_VAULT_CONTENT")],
                ..Default::default()
            },
            Some(&inner),
        )
        .unwrap();
    store.list();

    store.encrypt_folder(Some(&mid), "mid-vault-pw", params).unwrap();
    assert!(store.is_folder_encrypted(Some(&mid)));
    let mid_dir = store.folder_dir(Some(&mid)).unwrap();
    let mid_manifest_before = std::fs::read(mid_dir.join(FOLDER_MANIFEST_FILE)).unwrap();
    let mid_doc_before = std::fs::read(store.file_path(&mid_doc).unwrap()).unwrap();

    assert!(store.encrypt_folder(Some(&outer), "outer-pw", params).is_err());
    assert!(store.encrypt_folder(None, "root-pw", params).is_err());
    assert!(store.encrypt_folder(Some(&inner), "inner-pw", params).is_err());

    assert!(store.is_folder_encrypted(Some(&mid)));
    assert!(!store.is_folder_encrypted(Some(&outer)));
    assert!(!store.is_folder_encrypted(Some(&inner)));
    assert_eq!(std::fs::read(mid_dir.join(FOLDER_MANIFEST_FILE)).unwrap(), mid_manifest_before);
    assert_eq!(std::fs::read(store.file_path(&mid_doc).unwrap()).unwrap(), mid_doc_before);
    assert!(store.load(&mid_doc).unwrap().plain_text().contains("PRESERVED_VAULT_CONTENT"));
}

fn collect_all_block_ids(blocks: &[Block], out: &mut Vec<BlockId>) {
    for b in blocks {
        out.push(b.id);
        collect_all_block_ids(&b.children, out);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                collect_all_block_ids(&cell.blocks, out);
            }
        }
    }
}

fn assert_core_selection_and_id_invariants(c: &Core, ctx: &str) {
    let mut all_ids = Vec::new();
    collect_all_block_ids(&c.doc.blocks, &mut all_ids);
    let uniq: HashSet<BlockId> = all_ids.iter().copied().collect();
    assert_eq!(uniq.len(), all_ids.len(), "{ctx}: duplicate BlockId detected");
    assert!(!all_ids.is_empty(), "{ctx}: document lost all blocks");

    let check_pos = |p: Pos, label: &str| {
        if p.block == TITLE {
            let t = &c.doc.title.text;
            assert!(p.offset <= t.len(), "{ctx}: {label} title offset {} > {}", p.offset, t.len());
            assert!(t.is_char_boundary(p.offset), "{ctx}: {label} non-UTF8 title offset {}", p.offset);
        } else {
            let rt = c
                .text_of(p.block)
                .unwrap_or_else(|| panic!("{ctx}: {label} points to missing block {:?}", p.block));
            assert!(
                p.offset <= rt.text.len(),
                "{ctx}: {label} offset {} > len {} in {:?}",
                p.offset,
                rt.text.len(),
                p.block
            );
            assert!(
                rt.text.is_char_boundary(p.offset),
                "{ctx}: {label} offset {} is not a UTF-8 char boundary in {:?}",
                p.offset,
                rt.text
            );
        }
    };

    check_pos(c.sel.anchor, "sel.anchor");
    check_pos(c.sel.head, "sel.head");
    for (i, &es) in c.extra_sels.iter().enumerate() {
        check_pos(es.anchor, &format!("extra_sels[{i}].anchor"));
        check_pos(es.head, &format!("extra_sels[{i}].head"));
        assert_eq!(es.anchor.block, es.head.block, "{ctx}: extra_sels[{i}] spans blocks");
    }
    for (i, s) in c.all_selections().into_iter().enumerate() {
        check_pos(s.anchor, &format!("all_selections[{i}].anchor"));
        check_pos(s.head, &format!("all_selections[{i}].head"));
    }
}

#[test]
fn prop_multicursor_append_loaded_and_unwrapped_code_invariants() {
    let mut rng = Rng::new(0xC0DE_5E1F_0000_000B);
    let inserts = ["a", "xy", "中文", "🚀", "fn ", "()", "alpha", "  ", "é"];

    for trial in 0..90 {
        let long_code = (0..18)
            .map(|i| format!("tok_{i:02}_中文🚀_"))
            .collect::<String>();
        let init_blocks = vec![
            Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("Title 标题")),
            Block::text("alpha beta alpha 中文 🚀"),
            Block::new(
                BlockKind::Code {
                    lang: "Rust".into(),
                    caption: None,
                    wrap: false,
                    show_code: false,
                    raw: false,
                    lines: true,
                },
                RichText::plain(&long_code),
            ),
            Block::new(BlockKind::Bullet, RichText::plain("bullet alpha"))
                .with_children(vec![Block::text("nested 中文 item")]),
        ];
        let mut core = Core::new(Document {
            title: RichText::plain("Doc"),
            blocks: init_blocks,
            ..Default::default()
        });
        core.markdown = true;
        let first_id = core.doc.blocks[1].id;
        core.sel = Selection::caret(Pos::new(first_id, 0));

        let tail_batch_a = vec![
            Block::text(&format!("tail-a0-{trial} 中文")),
            Block::new(
                BlockKind::Code {
                    lang: "Python".into(),
                    caption: None,
                    wrap: false,
                    show_code: false,
                    raw: false,
                    lines: true,
                },
                RichText::plain(format!("print('tail_a1_{trial}') # {}", "x".repeat(160))),
            ),
        ];
        let tail_batch_b = vec![
            Block::text(&format!("tail-b0-{trial} 🚀")),
            Block::text(&format!("tail-b1-{trial}")),
        ];
        let tail_a_ids: Vec<BlockId> = tail_batch_a.iter().map(|b| b.id).collect();
        let tail_b_ids: Vec<BlockId> = tail_batch_b.iter().map(|b| b.id).collect();
        let mut loaded_tail_ids: HashSet<BlockId> = HashSet::new();
        let restrict_to_prefix = trial % 2 == 0;

        assert_core_selection_and_id_invariants(&core, &format!("trial {trial} init"));

        for step in 0..35 {
            let mut text_ids = Vec::new();
            let mut all_ids = Vec::new();
            collect_all_block_ids(&core.doc.blocks, &mut all_ids);
            for id in all_ids {
                if core.text_of(id).is_some() && (!restrict_to_prefix || !loaded_tail_ids.contains(&id)) {
                    text_ids.push(id);
                }
            }
            if text_ids.is_empty() {
                continue;
            }
            let op = rng.gen_range(11);
            match op {
                0 | 1 => {
                    let bid = *rng.pick(&text_ids);
                    let len = core.len_of(bid);
                    let raw_off = if len == 0 { 0 } else { rng.gen_range(len + 1) };
                    let _ = core.add_cursor(Pos::new(bid, raw_off));
                }
                2 | 3 => {
                    let s = *rng.pick(&inserts);
                    core.insert_text(s);
                }
                4 => {
                    if !restrict_to_prefix
                        || core
                            .all_selections()
                            .iter()
                            .all(|s| s.head.offset > 0 && s.anchor.offset > 0)
                    {
                        core.backspace();
                    }
                }
                5 => {
                    if !restrict_to_prefix
                        || core.all_selections().iter().all(|s| {
                            s.head.offset < core.len_of(s.head.block)
                                && s.anchor.offset < core.len_of(s.anchor.block)
                        })
                    {
                        core.delete_forward();
                    }
                }
                6 => {
                    core.enter();
                }
                7 => {
                    if !restrict_to_prefix {
                        let _ = core.select_next_occurrence();
                    }
                }
                8 => {
                    if rng.gen_bool() {
                        let _ = core.undo();
                    } else {
                        let _ = core.redo();
                    }
                }
                9 => {
                    let choice = rng.gen_range(3);
                    let before_len = core.doc.blocks.len();
                    match choice {
                        0 => {
                            let expected_delta = tail_a_ids
                                .iter()
                                .filter(|id| !loaded_tail_ids.contains(id))
                                .count();
                            core.append_loaded(tail_batch_a.clone());
                            assert_eq!(
                                core.doc.blocks.len(),
                                before_len + expected_delta,
                                "trial {trial} step {step}: append_loaded(batch_a) added wrong block count"
                            );
                            loaded_tail_ids.extend(&tail_a_ids);
                        }
                        1 => {
                            let expected_delta = tail_b_ids
                                .iter()
                                .filter(|id| !loaded_tail_ids.contains(id))
                                .count();
                            core.append_loaded(tail_batch_b.clone());
                            assert_eq!(
                                core.doc.blocks.len(),
                                before_len + expected_delta,
                                "trial {trial} step {step}: append_loaded(batch_b) added wrong block count"
                            );
                            loaded_tail_ids.extend(&tail_b_ids);
                        }
                        _ => {
                            let mut mixed = vec![tail_batch_a[0].clone()];
                            let fresh = Block::text(&format!("fresh-{trial}-{step}"));
                            let fresh_id = fresh.id;
                            mixed.push(fresh);
                            let a0_loaded = loaded_tail_ids.contains(&tail_a_ids[0]);
                            core.append_loaded(mixed);
                            let expected_delta = if a0_loaded { 1 } else { 2 };
                            assert_eq!(
                                core.doc.blocks.len(),
                                before_len + expected_delta,
                                "trial {trial} step {step}: partial overlap append_loaded added wrong count"
                            );
                            if !a0_loaded {
                                loaded_tail_ids.insert(tail_a_ids[0]);
                            }
                            loaded_tail_ids.insert(fresh_id);
                        }
                    }
                }
                _ => {
                    let _ = core.clear_extra_cursors();
                    let bid = *rng.pick(&text_ids);
                    let len = core.len_of(bid);
                    let off = core.text_of(bid).unwrap().text.floor_char_boundary(rng.gen_range(len + 1));
                    core.sel = Selection::caret(Pos::new(bid, off));
                }
            }
            assert_core_selection_and_id_invariants(&core, &format!("trial {trial} step {step} op {op}"));
            if restrict_to_prefix {
                for &tid in &loaded_tail_ids {
                    assert!(
                        core.block(tid).is_some(),
                        "trial {trial} step {step}: loaded tail block {tid:?} vanished after prefix op {op}"
                    );
                }
            }
        }

        let mut undo_count = 0usize;
        while core.undo() {
            undo_count += 1;
            assert_core_selection_and_id_invariants(&core, &format!("trial {trial} drain-undo {undo_count}"));
            if restrict_to_prefix {
                for &tid in &loaded_tail_ids {
                    assert!(core.block(tid).is_some(), "trial {trial}: loaded tail vanished during undo");
                }
            }
            if undo_count > 120 {
                break;
            }
        }
        for r in 0..undo_count {
            assert!(core.redo());
            assert_core_selection_and_id_invariants(&core, &format!("trial {trial} drain-redo {r}"));
        }
    }
}

fn assert_bidirectional_link_invariants(
    base: &Base,
    ta: TableId,
    f_ab: FieldId,
    tb: TableId,
    f_ba: FieldId,
    single_ab: bool,
    single_ba: bool,
    ctx: &str,
) {
    let t_a = base.table(ta).unwrap();
    let t_b = base.table(tb).unwrap();
    let alive_a: HashSet<RecId> = t_a.records.iter().map(|r| r.id).collect();
    let alive_b: HashSet<RecId> = t_b.records.iter().map(|r| r.id).collect();

    let mut edges_ab: HashSet<(RecId, RecId)> = HashSet::new();
    for r in &t_a.records {
        let links: &[RecId] = match r.get(f_ab) {
            Value::Links(l) => l,
            Value::Empty => &[],
            other => panic!("{ctx}: unexpected value in f_ab: {other:?}"),
        };
        let uniq: HashSet<RecId> = links.iter().copied().collect();
        assert_eq!(uniq.len(), links.len(), "{ctx}: duplicate links in A[{:?}].f_ab", r.id);
        if single_ab {
            assert!(links.len() <= 1, "{ctx}: opts.single violated on A[{:?}].f_ab: {links:?}", r.id);
        }
        for &b in links {
            assert!(alive_b.contains(&b), "{ctx}: dangling link A[{:?}] -> dead B[{b:?}]", r.id);
            edges_ab.insert((r.id, b));
        }
    }

    let mut edges_ba: HashSet<(RecId, RecId)> = HashSet::new();
    for r in &t_b.records {
        let links: &[RecId] = match r.get(f_ba) {
            Value::Links(l) => l,
            Value::Empty => &[],
            other => panic!("{ctx}: unexpected value in f_ba: {other:?}"),
        };
        let uniq: HashSet<RecId> = links.iter().copied().collect();
        assert_eq!(uniq.len(), links.len(), "{ctx}: duplicate links in B[{:?}].f_ba", r.id);
        if single_ba {
            assert!(links.len() <= 1, "{ctx}: opts.single violated on B[{:?}].f_ba: {links:?}", r.id);
        }
        for &a in links {
            assert!(alive_a.contains(&a), "{ctx}: dangling backlink B[{:?}] -> dead A[{a:?}]", r.id);
            edges_ba.insert((a, r.id));
        }
    }

    assert_eq!(
        edges_ab, edges_ba,
        "{ctx}: bidirectional link asymmetry (single_ab={single_ab}, single_ba={single_ba})"
    );
}

fn collect_bodies_map(base: &Base) -> BTreeMap<(TableId, RecId), Option<String>> {
    let mut out = BTreeMap::new();
    for t in &base.tables {
        for r in &t.records {
            out.insert((t.id, r.id), r.body_text().map(str::to_string));
        }
    }
    out
}

#[test]
fn prop_table_bidirectional_links_single_cardinality_and_record_bodies_sqlite() {
    let mut rng = Rng::new(0xCE67_7AB1_0000_000C);

    {
        let dir = TempDir::new("ce7-non-resurrection");
        let db = dir.join("ce7.sqlite");
        let mut d = TableDoc::new(Base::blank_seeded(0, 77));
        let tid = d.base.tables[0].id;
        let rids: Vec<RecId> = d.base.table(tid).unwrap().records.iter().map(|r| r.id).collect();
        assert!(rids.len() >= 2);
        let (r1, r2) = (rids[0], rids[1]);
        assert!(d.set_record_body(tid, r1, Some("<p>Body One</p>")));
        assert!(d.set_record_body(tid, r2, Some("<p>Body Two</p>")));
        table_sqlite::create(&db, &d.base).unwrap();
        d.dirty = Dirty::default();

        assert!(d.set_record_body(tid, r1, None));
        assert!(d.remove_records(tid, &[r1]));
        assert!(d.undo());
        assert_eq!(d.get_record_body(tid, r1), None);

        table_sqlite::save(&db, &d.base, &d.dirty).unwrap();
        d.dirty = Dirty::default();

        let disk = table_sqlite::load(&db).unwrap();
        assert_eq!(
            collect_bodies_map(&disk),
            collect_bodies_map(&d.base),
            "CE-7 regression: deleted record body resurrected on disk after set_record_body(None) -> remove -> undo -> save"
        );
    }

    let single_combos = [(false, false), (true, false), (false, true), (true, true)];
    for (combo_idx, &(single_ab, single_ba)) in single_combos.iter().enumerate() {
        for trial in 0..8 {
            let dir = TempDir::new(&format!("ce67-{combo_idx}-{trial}"));
            let db = dir.join("base.sqlite");
            let mut d = TableDoc::new(Base::blank_seeded(0, ((combo_idx * 100 + trial) as u64) + 1));
            let ta = d.base.tables[0].id;
            let tb = d.add_table("Projects");
            let f_ab = d
                .add_field(
                    ta,
                    None,
                    "Project",
                    FieldType::Link,
                    FieldOpts {
                        link_table: Some(tb),
                        back: Some(0),
                        single: single_ab,
                        ..Default::default()
                    },
                )
                .unwrap();
            let f_ba = d.base.table(ta).unwrap().field(f_ab).unwrap().opts.back.unwrap();
            if single_ba {
                let mut back_field = d.base.table(tb).unwrap().field(f_ba).unwrap().clone();
                back_field.opts.single = true;
                assert!(d.change_field(tb, back_field));
            }
            let mut d = TableDoc::new(d.base);
            table_sqlite::create(&db, &d.base).unwrap();

            for step in 0..24 {
                let ids_a: Vec<RecId> = d.base.table(ta).unwrap().records.iter().map(|r| r.id).collect();
                let ids_b: Vec<RecId> = d.base.table(tb).unwrap().records.iter().map(|r| r.id).collect();
                let op = rng.gen_range(9);
                match op {
                    0 => {
                        let pick_n = rng.gen_range(ids_b.len().min(3) + 1);
                        let mut targets = Vec::new();
                        for _ in 0..pick_n {
                            if !ids_b.is_empty() {
                                targets.push(*rng.pick(&ids_b));
                            }
                        }
                        d.add_records(ta, None, 1, &[(f_ab, Value::Links(targets))]);
                    }
                    1 => {
                        let pick_n = rng.gen_range(ids_a.len().min(3) + 1);
                        let mut targets = Vec::new();
                        for _ in 0..pick_n {
                            if !ids_a.is_empty() {
                                targets.push(*rng.pick(&ids_a));
                            }
                        }
                        d.add_records(tb, None, 1, &[(f_ba, Value::Links(targets))]);
                    }
                    2 => {
                        if !ids_a.is_empty() {
                            let rid = *rng.pick(&ids_a);
                            let pick_n = rng.gen_range(ids_b.len().min(3) + 1);
                            let mut targets = Vec::new();
                            for _ in 0..pick_n {
                                if !ids_b.is_empty() {
                                    targets.push(*rng.pick(&ids_b));
                                }
                            }
                            d.set_cells(ta, vec![(rid, f_ab, Value::Links(targets))]);
                        }
                    }
                    3 => {
                        if !ids_b.is_empty() {
                            let rid = *rng.pick(&ids_b);
                            let pick_n = rng.gen_range(ids_a.len().min(3) + 1);
                            let mut targets = Vec::new();
                            for _ in 0..pick_n {
                                if !ids_a.is_empty() {
                                    targets.push(*rng.pick(&ids_a));
                                }
                            }
                            d.set_cells(tb, vec![(rid, f_ba, Value::Links(targets))]);
                        }
                    }
                    4 => {
                        if rng.gen_bool() && !ids_a.is_empty() {
                            let rid = *rng.pick(&ids_a);
                            d.duplicate_records(ta, &[rid]);
                        } else if !ids_b.is_empty() {
                            let rid = *rng.pick(&ids_b);
                            d.duplicate_records(tb, &[rid]);
                        }
                    }
                    5 => {
                        let use_a = rng.gen_bool();
                        let (tid, pool) = if use_a { (ta, &ids_a) } else { (tb, &ids_b) };
                        if !pool.is_empty() {
                            let rid = *rng.pick(pool);
                            if rng.gen_bool() {
                                let xml = format!("<p>Body c={combo_idx} t={trial} s={step} 中文</p>");
                                d.set_record_body(tid, rid, Some(&xml));
                            } else {
                                d.set_record_body(tid, rid, None);
                            }
                        }
                    }
                    6 => {
                        if rng.gen_bool() && ids_a.len() > 1 {
                            let rid = *rng.pick(&ids_a);
                            d.remove_records(ta, &[rid]);
                        } else if ids_b.len() > 1 {
                            let rid = *rng.pick(&ids_b);
                            d.remove_records(tb, &[rid]);
                        }
                    }
                    7 => {
                        let _ = d.undo();
                    }
                    _ => {
                        let _ = d.redo();
                    }
                }

                let ctx = format!("combo=({single_ab},{single_ba}) trial={trial} step={step} op={op}");
                assert_bidirectional_link_invariants(&d.base, ta, f_ab, tb, f_ba, single_ab, single_ba, &ctx);

                if step % 4 == 3 || step == 23 {
                    table_sqlite::save(&db, &d.base, &d.dirty).unwrap();
                    d.dirty = Dirty::default();
                    let disk = table_sqlite::load(&db).unwrap();
                    assert_bidirectional_link_invariants(&disk, ta, f_ab, tb, f_ba, single_ab, single_ba, &format!("{ctx} disk"));
                    assert_eq!(
                        collect_bodies_map(&disk),
                        collect_bodies_map(&d.base),
                        "{ctx}: incremental sqlite::save diverged from in-memory _record_bodies"
                    );
                }
            }
        }
    }
}

fn assert_well_formed_xml_no_ctrl(xml_bytes: &[u8], entry_name: &str, ctx: &str) {
    let xml = std::str::from_utf8(xml_bytes)
        .unwrap_or_else(|e| panic!("{ctx}: {entry_name} invalid UTF-8: {e}"));
    for (idx, &b) in xml.as_bytes().iter().enumerate() {
        assert!(
            b >= 0x20 || matches!(b, b'\t' | b'\n' | b'\r'),
            "{ctx}: {entry_name} contains raw control byte 0x{b:02x} at offset {idx}"
        );
    }
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => {}
            Err(e) => panic!("{ctx}: {entry_name} malformed XML: {e}"),
        }
    }
}

fn rand_adversarial_text(rng: &mut Rng) -> String {
    let atoms = [
        "",
        "plain",
        "<tag>",
        "</close>",
        "a & b &amp; c",
        "\"double\" & 'single'",
        "]]>cdata",
        "<!-- comment -->",
        "<script>alert(1)</script>",
        "\0",
        "\x01\x07\x08\x0B\x0C\x1B\x1F",
        "\t\r\n",
        "中文标题段落",
        "🚀👨‍👩‍👧‍👦",
        "مرحبا",
        "e\u{0301}",
        "x^2 + y^2 < z^2",
    ];
    let n = rng.gen_range(5);
    let mut out = String::new();
    for _ in 0..n {
        out.push_str(rng.pick(&atoms));
    }
    out
}

fn rand_rich_text(rng: &mut Rng) -> RichText {
    let mut rt = RichText::default();
    let spans = 1 + rng.gen_range(3);
    for _ in 0..spans {
        let s = rand_adversarial_text(rng);
        let marks = Marks {
            bold: rng.gen_bool(),
            italic: rng.gen_bool(),
            underline: rng.gen_bool(),
            strike: rng.gen_bool(),
            code: rng.gen_bool(),
            link: rng.gen_bool().then(|| "https://example.com/a?x=1&y=\"2\"".to_string()),
            ..Default::default()
        };
        rt.push(&s, marks);
    }
    rt
}

#[test]
fn prop_docx_epub_mdz_export_zip_and_xml_safety() {
    let mut rng = Rng::new(0xE00C_E90B_0000_000D);
    let langs = ["Rust", "Markdown", "XML", "Plain Text", "C++", "Python"];

    for trial in 0..35 {
        let block_n = 1 + rng.gen_range(10);
        let mut blocks = Vec::with_capacity(block_n);
        for _ in 0..block_n {
            let kind_sel = rng.gen_range(10);
            let blk = match kind_sel {
                0 => Block::new(BlockKind::Text, rand_rich_text(&mut rng)),
                1 => Block::new(
                    BlockKind::Heading {
                        level: (1 + rng.gen_range(6)) as u8,
                        seq_auto: rng.gen_bool(),
                    },
                    rand_rich_text(&mut rng),
                ),
                2 => Block::new(BlockKind::Bullet, rand_rich_text(&mut rng))
                    .with_children(vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))]),
                3 => Block::new(
                    BlockKind::Ordered { seq: rng.gen_bool().then(|| 1 + rng.gen_range(5) as u32) },
                    rand_rich_text(&mut rng),
                ),
                4 => Block::new(BlockKind::Todo { done: rng.gen_bool() }, rand_rich_text(&mut rng)),
                5 => Block::new(BlockKind::Quote, rand_rich_text(&mut rng))
                    .with_children(vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))]),
                6 => Block::new(
                    BlockKind::Callout {
                        emoji: if rng.gen_bool() { "💡".into() } else { "<&>".into() },
                        bg: None,
                        border: None,
                        text_color: None,
                        md: None,
                    },
                    RichText::default(),
                )
                .with_children(vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))]),
                7 => Block::new(
                    BlockKind::Code {
                        lang: (*rng.pick(&langs)).to_string(),
                        caption: rng.gen_bool().then(|| rand_adversarial_text(&mut rng)),
                        wrap: rng.gen_bool(),
                        show_code: false,
                        raw: false,
                        lines: true,
                    },
                    RichText::plain(rand_adversarial_text(&mut rng)),
                ),
                8 => Block::new(BlockKind::Divider, RichText::default()),
                _ => {
                    let t = DocTable {
                        col_widths: vec![120., 140.],
                        header_rows: 1,
                        header_col: false,
                        caption: rng.gen_bool().then(|| rand_adversarial_text(&mut rng)),
                        rows: vec![
                            vec![
                                DocTableCell {
                                    blocks: vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))],
                                    bg: None,
                                    valign: None,
                                    colspan: 1,
                                    rowspan: 1,
                                },
                                DocTableCell {
                                    blocks: vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))],
                                    bg: None,
                                    valign: None,
                                    colspan: 1,
                                    rowspan: 1,
                                },
                            ],
                            vec![
                                DocTableCell {
                                    blocks: vec![Block::text("")],
                                    bg: None,
                                    valign: None,
                                    colspan: 1,
                                    rowspan: 1,
                                },
                                DocTableCell {
                                    blocks: vec![Block::new(BlockKind::Text, rand_rich_text(&mut rng))],
                                    bg: None,
                                    valign: None,
                                    colspan: 1,
                                    rowspan: 1,
                                },
                            ],
                        ],
                        nowrap: vec![false, false],
                    };
                    Block::new(BlockKind::Table(t), RichText::default())
                }
            };
            blocks.push(blk);
        }

        let doc = Document {
            title: RichText::plain(rand_adversarial_text(&mut rng)),
            blocks,
            ..Default::default()
        };
        let author = rand_adversarial_text(&mut rng);
        let ctx_tag = format!("trial {trial}");

        let (docx_bytes, docx_rep) = export_docx_bytes(
            &doc,
            &DocxOptions { author: Some(&author), ..Default::default() },
        )
        .unwrap_or_else(|e| panic!("{ctx_tag}: export_docx_bytes failed: {e}"));
        assert_eq!(docx_rep.bytes_written, docx_bytes.len());
        let mut docx_zip = ZipArchive::open(Cursor::new(docx_bytes.as_slice()), docx_bytes.len() as u64).unwrap();
        let mut docx_names = HashSet::new();
        let docx_entries = docx_zip.entries.clone();
        for entry in &docx_entries {
            assert!(!entry.is_symlink, "{ctx_tag}: docx symlink entry {}", entry.name);
            validate_safe_rel_path(&entry.name).unwrap();
            docx_names.insert(entry.name.clone());
            let data = docx_zip.read_entry_bytes(entry, 16 * 1024 * 1024).unwrap();
            if entry.name.ends_with(".xml") || entry.name.ends_with(".rels") {
                assert_well_formed_xml_no_ctrl(&data, &entry.name, &format!("{ctx_tag} docx"));
            }
        }
        assert!(docx_names.contains("[Content_Types].xml"));
        assert!(docx_names.contains("_rels/.rels"));
        assert!(docx_names.contains("word/document.xml"));

        let (epub_bytes, epub_rep) = export_epub_bytes(
            &doc,
            &EpubOptions {
                author: Some(&author),
                split_chapters: rng.gen_bool(),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{ctx_tag}: export_epub_bytes failed: {e}"));
        assert_eq!(epub_rep.bytes_written, epub_bytes.len());
        let mut epub_zip = ZipArchive::open(Cursor::new(epub_bytes.as_slice()), epub_bytes.len() as u64).unwrap();
        let epub_entries = epub_zip.entries.clone();
        assert!(!epub_entries.is_empty());
        assert_eq!(epub_entries[0].name, "mimetype");
        assert_eq!(epub_entries[0].method, 0, "{ctx_tag}: epub mimetype must be stored uncompressed");
        assert_eq!(
            epub_zip.read_entry_bytes(&epub_entries[0], 1024).unwrap(),
            b"application/epub+zip"
        );
        let mut epub_names = HashSet::new();
        for entry in &epub_entries {
            assert!(!entry.is_symlink, "{ctx_tag}: epub symlink entry {}", entry.name);
            validate_safe_rel_path(&entry.name).unwrap();
            epub_names.insert(entry.name.clone());
            let data = epub_zip.read_entry_bytes(entry, 16 * 1024 * 1024).unwrap();
            if entry.name.ends_with(".xml")
                || entry.name.ends_with(".opf")
                || entry.name.ends_with(".xhtml")
            {
                assert_well_formed_xml_no_ctrl(&data, &entry.name, &format!("{ctx_tag} epub"));
            }
        }
        assert!(epub_names.contains("META-INF/container.xml"));

        let (mdz_bytes, mdz_rep) = export_mdz_bytes(&doc, &MdzExportOptions::default())
            .unwrap_or_else(|e| panic!("{ctx_tag}: export_mdz_bytes failed: {e}"));
        assert_eq!(mdz_rep.bytes_written, mdz_bytes.len());
        let mut mdz_zip = ZipArchive::open(Cursor::new(mdz_bytes.as_slice()), mdz_bytes.len() as u64).unwrap();
        let mdz_entries = mdz_zip.entries.clone();
        let mut mdz_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for entry in &mdz_entries {
            assert!(!entry.is_symlink, "{ctx_tag}: mdz symlink entry {}", entry.name);
            validate_safe_rel_path(&entry.name).unwrap();
            let data = mdz_zip.read_entry_bytes(entry, 16 * 1024 * 1024).unwrap();
            mdz_files.insert(entry.name.clone(), data);
        }
        let manifest_raw = mdz_files.get("manifest.json").expect("mdz manifest.json");
        let manifest: MdzManifest = serde_json::from_slice(manifest_raw).unwrap();
        assert_eq!(manifest.format, MDZ_FORMAT);
        assert_eq!(manifest.version, MDZ_VERSION);
        let md_entry = mdz_files.get(&manifest.entry).expect("mdz main entry");
        let md_str = std::str::from_utf8(md_entry).expect("mdz markdown valid UTF-8");
        assert!(!md_str.is_empty() || doc.blocks.is_empty());
    }
}
