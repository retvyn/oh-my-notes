use base64::Engine;
use fdl_core::clipper::fetch::localize_images;
use fdl_core::clipper::{ClipOptions, clip_html, save_clipped_note};
use fdl_core::docxml;
use fdl_core::editor::core::Core;
use fdl_core::local_backup::{
    BackupSpaceInput, BackupTrigger, LocalBackupManifest, LocalRestoreOptions, MANIFEST_FILE,
    MANIFEST_KIND, SCHEMA_VERSION, create_backup_from, is_backup_filename, list_backups,
    restore_backup_into,
};
use fdl_core::model::{Block, BlockId, BlockKind, Document, RichText, Table, TableCell};
use fdl_core::remote::cloud::conflict::{
    self, Conflict, Region, all as all_conflicts, count as conflict_count, load as load_conflicts,
};
use fdl_core::remote::crypt::{CRYPT_HEADER_KEY, EncryptedBackend, KdfParams};
use fdl_core::remote::storage_sync::{RemoteBackend, RemoteObject};
use fdl_core::store::Store;
use fdl_core::table::{Base, Dirty, Doc as TableDoc, Op as TableOp, Value, sqlite as table_sqlite};
use fdl_core::vfs::TestDir;
use fdl_core::zip_io::ZipArchive;
use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn count_ext_files(dir: &Path, ext: &str) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let s = name.to_string_lossy();
            !s.starts_with('.')
                && e.path().is_file()
                && e.path().extension().and_then(|x| x.to_str()) == Some(ext)
        })
        .count()
}

fn snapshot_dir(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            out.insert(name, std::fs::read(&p).unwrap());
        }
    }
    out
}

fn has_stray_temp(dir: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".tmp") || name.contains(".tmp.") {
            return Some(p);
        }
        if p.is_dir()
            && let Some(hit) = has_stray_temp(&p)
        {
            return Some(hit);
        }
    }
    None
}

fn collect_block_ids(blocks: &[Block]) -> Vec<BlockId> {
    let mut out = Vec::new();
    for b in blocks {
        out.push(b.id);
        out.extend(collect_block_ids(&b.children));
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                out.extend(collect_block_ids(&cell.blocks));
            }
        }
    }
    out
}

fn collect_image_srcs(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    for b in blocks {
        if let BlockKind::Image { src, .. } = &b.kind {
            out.push(src.clone());
        }
        out.extend(collect_image_srcs(&b.children));
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                out.extend(collect_image_srcs(&cell.blocks));
            }
        }
    }
    out
}

fn make_image_block(src: &str) -> Block {
    Block::new(
        BlockKind::Image {
            src_kind: "src".into(),
            src: src.into(),
            width: None,
            height: None,
            caption: None,
            crop: None,
            share: None,
        },
        RichText::default(),
    )
}

#[derive(Clone, Default)]
struct MemBackend {
    files: Arc<Mutex<BTreeMap<String, (Vec<u8>, Option<u64>, u64)>>>,
    ver: Arc<Mutex<u64>>,
}

impl MemBackend {
    fn raw_keys(&self) -> Vec<String> {
        self.files.lock().unwrap().keys().cloned().collect()
    }
}

impl RemoteBackend for MemBackend {
    fn test_connection(&self) -> Result<(), String> {
        Ok(())
    }

    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        Ok(self
            .files
            .lock()
            .unwrap()
            .iter()
            .map(|(k, (b, m, v))| RemoteObject {
                key: k.clone(),
                etag: format!("e-{v}"),
                size: b.len() as u64,
                mtime_ms: *m,
            })
            .collect())
    }

    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        self.files
            .lock()
            .unwrap()
            .get(rel_path)
            .map(|(b, _, _)| b.clone())
            .ok_or_else(|| format!("missing {rel_path}"))
    }

    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    fn put_object_with_mtime(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
    ) -> Result<Option<String>, String> {
        let mut v = self.ver.lock().unwrap();
        *v += 1;
        let ver = *v;
        self.files
            .lock()
            .unwrap()
            .insert(rel_path.to_string(), (bytes.to_vec(), mtime_ms, ver));
        Ok(Some(format!("e-{ver}")))
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        self.files.lock().unwrap().remove(rel_path);
        Ok(())
    }

    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        Ok(self
            .files
            .lock()
            .unwrap()
            .get(rel_path)
            .and_then(|(_, m, _)| *m))
    }
}

fn seed_backup_space(dir: &Path, body: &str) {
    for sub in [".ohmynote/meta", ".assets", "sub"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    std::fs::write(dir.join(".ohmynote/format.json"), br#"{"format":6,"id":"space-idemp"}"#)
        .unwrap();
    std::fs::write(dir.join(".ohmynote/meta/pins.json"), br#"{"pinned":true}"#).unwrap();
    std::fs::write(dir.join(".assets/sample.png"), b"\x89PNG\r\n\x1a\nbackup-img").unwrap();
    std::fs::write(dir.join("note.md"), body).unwrap();
    std::fs::write(dir.join("sub/child.md"), "# Child\n\nunchanged\n").unwrap();
}

fn seed_backup_settings(
    settings_dir: &Path,
    folders_file: &Path,
    spaces: &[BackupSpaceInput],
    backup_dir: &Path,
) {
    std::fs::create_dir_all(settings_dir).unwrap();
    if let Some(parent) = folders_file.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(
        settings_dir.join("preferences.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "language": "en",
            "local_backup_dir": backup_dir,
            "local_backup_max_count": 5
        }))
        .unwrap(),
    )
    .unwrap();
    let folders: Vec<_> = spaces
        .iter()
        .map(|s| serde_json::json!({ "key": s.key, "path": s.path, "space_name": s.name }))
        .collect();
    std::fs::write(
        folders_file,
        serde_json::to_vec_pretty(&serde_json::json!({
            "v": 1,
            "active_space": spaces.first().map(|s| s.key.as_str()),
            "folders": folders
        }))
        .unwrap(),
    )
    .unwrap();
}

fn read_archive_contents(archive_path: &Path) -> (LocalBackupManifest, BTreeMap<String, Vec<u8>>) {
    let mut zip = ZipArchive::open_file(archive_path).unwrap();
    let entries = zip.entries.clone();
    let mut manifest = None;
    let mut files = BTreeMap::new();
    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let bytes = zip.read_entry_bytes(&entry, 16 * 1024 * 1024).unwrap();
        if entry.name == MANIFEST_FILE {
            let parsed: LocalBackupManifest = serde_json::from_slice(&bytes).unwrap();
            manifest = Some(parsed);
        } else {
            files.insert(entry.name, bytes);
        }
    }
    (manifest.expect("manifest.json missing"), files)
}

fn sql_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn query_sql_rows(conn: &Connection, sql: &str) -> Vec<Vec<SqlValue>> {
    let mut stmt = conn.prepare(sql).unwrap();
    let cols = stmt.column_count();
    stmt.query_map([], |row| {
        (0..cols)
            .map(|i| row.get::<_, SqlValue>(i))
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

#[test]
fn clipper_double_save_is_idempotent() {
    let dir = TestDir::new("idemp-clipper");
    let lib = dir.join("lib");
    let mut store = Store::open_at(lib.clone()).unwrap();
    let html = "<html><head><title>Clipped Idempotency</title><meta name=\"author\" content=\"Grace\"></head><body><article><p>Deterministic clipped article body with enough words to extract cleanly into a saved note.</p></article></body></html>";
    let opts = ClipOptions {
        tags: vec!["web".into(), "idempotent".into()],
        ..Default::default()
    };
    let note = clip_html(html, "https://example.com/articles/idempotent-clip", &opts).unwrap();

    let md_id_1 = save_clipped_note(&mut store, &note.doc, None, true).unwrap();
    let md_path_1 = store.file_path(&md_id_1).unwrap();
    let md_bytes_1 = std::fs::read(&md_path_1).unwrap();
    assert_eq!(store.list().len(), 1);
    assert_eq!(count_ext_files(&lib, "md"), 1);

    let md_id_2 = save_clipped_note(&mut store, &note.doc, None, true).unwrap();
    assert_eq!(md_id_1, md_id_2);
    assert_eq!(store.list().len(), 1);
    assert_eq!(store.file_path(&md_id_2).unwrap(), md_path_1);
    assert_eq!(std::fs::read(&md_path_1).unwrap(), md_bytes_1);
    assert_eq!(count_ext_files(&lib, "md"), 1);

    let xml_id_1 = save_clipped_note(&mut store, &note.doc, None, false).unwrap();
    assert_ne!(xml_id_1, md_id_1);
    let xml_path_1 = store.file_path(&xml_id_1).unwrap();
    assert_eq!(xml_path_1.extension().and_then(|e| e.to_str()), Some("xml"));
    assert_eq!(store.list().len(), 2);
    assert_eq!(count_ext_files(&lib, "md"), 1);
    assert_eq!(count_ext_files(&lib, "xml"), 1);

    let xml_id_2 = save_clipped_note(&mut store, &note.doc, None, false).unwrap();
    assert_eq!(xml_id_1, xml_id_2);
    assert_eq!(store.list().len(), 2);
    assert_eq!(count_ext_files(&lib, "xml"), 1);
}

#[test]
fn data_images_extract_twice_is_idempotent() {
    let root = TestDir::new("idemp-data-images");
    let png_bytes = b"\x89PNG\r\n\x1a\nidempotency-inline-png-payload-42";
    let data_uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png_bytes)
    );

    let mut cell = TableCell::empty();
    cell.blocks = vec![make_image_block(&data_uri)];
    let table = Table {
        col_widths: vec![120.0],
        header_rows: 0,
        header_col: false,
        caption: None,
        rows: vec![vec![cell]],
        nowrap: vec![],
    };
    let original_blocks = vec![
        make_image_block(&data_uri),
        Block::new(BlockKind::Table(table), RichText::default()),
    ];

    let mut run_1 = original_blocks.clone();
    let report_1 = localize_images(&mut run_1, "https://example.com/doc", &root, false, None);
    assert_eq!(report_1.saved, 2);
    assert_eq!(report_1.failed, 0);
    assert_eq!(report_1.skipped, 0);

    let assets_dir = root.join(".assets");
    let assets_1 = snapshot_dir(&assets_dir);
    assert_eq!(assets_1.len(), 1);
    let (asset_name, asset_bytes) = assets_1.iter().next().unwrap();
    assert!(asset_name.starts_with("b64-") && asset_name.ends_with(".png"));
    assert_eq!(asset_bytes.as_slice(), png_bytes);
    let expected_src = format!(".assets/{asset_name}");
    let paths_1 = collect_image_srcs(&run_1);
    assert_eq!(paths_1, vec![expected_src.clone(), expected_src]);

    let report_repeat = localize_images(&mut run_1, "https://example.com/doc", &root, false, None);
    assert_eq!(report_repeat.saved, 0);
    assert_eq!(report_repeat.failed, 0);
    assert_eq!(snapshot_dir(&assets_dir), assets_1);
    assert_eq!(collect_image_srcs(&run_1), paths_1);

    let mut run_2 = original_blocks.clone();
    let report_2 = localize_images(&mut run_2, "https://example.com/doc", &root, false, None);
    assert_eq!(report_2.saved, 2);
    assert_eq!(report_2.failed, 0);
    assert_eq!(snapshot_dir(&assets_dir), assets_1);
    assert_eq!(collect_image_srcs(&run_2), paths_1);
    assert_eq!(has_stray_temp(&root), None);
}

#[test]
fn editor_append_loaded_twice_is_idempotent() {
    let initial = Document {
        title: RichText::plain("Progressive Loaded Note"),
        blocks: vec![Block::text("head-alpha"), Block::text("head-beta")],
        ..Default::default()
    };
    let mut core = Core::new(initial);

    let mut nested = Block::text("tail-parent");
    nested.children.push(Block::text("tail-child"));
    let batch = vec![
        Block::text("tail-one"),
        nested,
        Block::text("tail-two"),
    ];

    core.append_loaded(batch.clone());
    let count_1 = core.doc.blocks.len();
    let ids_1 = collect_block_ids(&core.doc.blocks);
    let xml_1 = docxml::serialize(&core.doc);
    let struct_gen_1 = core.struct_gen;
    assert_eq!(count_1, 5);
    assert_eq!(ids_1.len(), 6);

    core.append_loaded(batch.clone());
    assert_eq!(core.doc.blocks.len(), count_1);
    assert_eq!(collect_block_ids(&core.doc.blocks), ids_1);
    assert_eq!(docxml::serialize(&core.doc), xml_1);
    assert_eq!(core.struct_gen, struct_gen_1);

    let fresh_tail = Block::text("tail-three");
    let overlap_batch = vec![batch[1].clone(), fresh_tail.clone()];
    core.append_loaded(overlap_batch.clone());
    let count_2 = core.doc.blocks.len();
    let ids_2 = collect_block_ids(&core.doc.blocks);
    let xml_2 = docxml::serialize(&core.doc);
    assert_eq!(count_2, 6);
    assert_eq!(ids_2.last().copied(), Some(fresh_tail.id));

    core.append_loaded(overlap_batch);
    assert_eq!(core.doc.blocks.len(), count_2);
    assert_eq!(collect_block_ids(&core.doc.blocks), ids_2);
    assert_eq!(docxml::serialize(&core.doc), xml_2);
}

#[test]
fn store_restore_twice_is_idempotent() {
    let dir = TestDir::new("idemp-store-restore");
    let lib = dir.join("lib");
    let mut store = Store::open_at(lib.clone()).unwrap();

    let note = Document {
        title: RichText::plain("Restorable Note"),
        blocks: vec![Block::text("body preserved across double restore")],
        ..Default::default()
    };
    let id = store.create_from(&note).unwrap();
    store.delete(&id, None).unwrap();

    let active_trashed: BTreeSet<String> = store.list().into_iter().map(|e| e.id).collect();
    let trash_before: BTreeSet<String> = store.list_trash().into_iter().map(|e| e.id).collect();
    assert!(!active_trashed.contains(&id));
    assert!(trash_before.contains(&id));
    assert!(active_trashed.is_disjoint(&trash_before));

    let moved_1 = store.restore(&id).unwrap();
    assert!(!moved_1);
    let active_1: BTreeSet<String> = store.list().into_iter().map(|e| e.id).collect();
    let trash_1: BTreeSet<String> = store.list_trash().into_iter().map(|e| e.id).collect();
    assert_eq!(active_1.len(), 1);
    assert!(active_1.contains(&id));
    assert!(trash_1.is_empty());
    assert!(active_1.is_disjoint(&trash_1));
    let path_1 = store.file_path(&id).unwrap();
    let bytes_1 = std::fs::read(&path_1).unwrap();
    let loaded_1 = store.load(&id).unwrap();

    let moved_2 = store.restore(&id).unwrap();
    assert_eq!(moved_2, moved_1);
    let active_2: BTreeSet<String> = store.list().into_iter().map(|e| e.id).collect();
    let trash_2: BTreeSet<String> = store.list_trash().into_iter().map(|e| e.id).collect();
    assert_eq!(active_2, active_1);
    assert_eq!(trash_2, trash_1);
    assert!(active_2.is_disjoint(&trash_2));
    assert_eq!(store.file_path(&id).unwrap(), path_1);
    assert_eq!(std::fs::read(&path_1).unwrap(), bytes_1);
    let loaded_2 = store.load(&id).unwrap();
    assert_eq!(loaded_2.title.text, loaded_1.title.text);
    assert_eq!(loaded_2.plain_text(), loaded_1.plain_text());
    assert_eq!(count_ext_files(&lib, "xml"), 1);

    drop(store);
    let mut reopened = Store::open_at(lib.clone()).unwrap();
    let active_reopened: BTreeSet<String> = reopened.list().into_iter().map(|e| e.id).collect();
    let trash_reopened: BTreeSet<String> =
        reopened.list_trash().into_iter().map(|e| e.id).collect();
    assert_eq!(active_reopened, active_1);
    assert!(trash_reopened.is_empty());
    assert!(active_reopened.is_disjoint(&trash_reopened));
    assert_eq!(reopened.load(&id).unwrap().plain_text(), loaded_1.plain_text());
    assert_eq!(has_stray_temp(&lib), None);
}

#[test]
fn local_backup_double_trigger_is_idempotent() {
    let wrap = TestDir::new("idemp-local-backup");
    let space = wrap.join("Workspace");
    let settings_dir = wrap.join("settings");
    let folders_file = wrap.join("folders.json");
    let backup_dir = wrap.join("backups");
    let bounded_dir = wrap.join("backups-bounded");

    seed_backup_space(&space, "# Daily Note\n\nunchanged workspace payload\n");
    let spaces = vec![BackupSpaceInput {
        key: "space-1".into(),
        name: "Workspace".into(),
        path: space.clone(),
    }];
    seed_backup_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

    let r1 = create_backup_from(
        &backup_dir,
        &spaces,
        &settings_dir,
        &folders_file,
        BackupTrigger::Auto,
        None,
        "0.0.8",
    )
    .unwrap();
    let r2 = create_backup_from(
        &backup_dir,
        &spaces,
        &settings_dir,
        &folders_file,
        BackupTrigger::Auto,
        None,
        "0.0.8",
    )
    .unwrap();

    assert!(r1.path.is_file() && r2.path.is_file());
    assert!(is_backup_filename(&r1.file_name) && is_backup_filename(&r2.file_name));
    assert_ne!(r1.file_name, r2.file_name);
    assert_eq!(r1.space_count, r2.space_count);
    assert_eq!(r1.file_count, r2.file_count);
    assert_eq!(r1.total_bytes, r2.total_bytes);

    let (m1, payload_1) = read_archive_contents(&r1.path);
    let (m2, payload_2) = read_archive_contents(&r2.path);
    assert_eq!(m1.schema_version, SCHEMA_VERSION);
    assert_eq!(m1.kind, MANIFEST_KIND);
    assert_eq!(m2.schema_version, SCHEMA_VERSION);
    assert_eq!(m2.kind, MANIFEST_KIND);
    assert_eq!(m1.spaces, m2.spaces);
    assert_eq!(m1.config_files, m2.config_files);
    assert_eq!(m1.total_files, m2.total_files);
    assert_eq!(m1.total_bytes, m2.total_bytes);
    assert_eq!(payload_1, payload_2);

    let listed = list_backups(&backup_dir).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|e| e.valid && e.error.is_none()));
    assert_eq!(has_stray_temp(&backup_dir), None);

    let b1 = create_backup_from(
        &bounded_dir,
        &spaces,
        &settings_dir,
        &folders_file,
        BackupTrigger::Auto,
        Some(1),
        "0.0.8",
    )
    .unwrap();
    let b2 = create_backup_from(
        &bounded_dir,
        &spaces,
        &settings_dir,
        &folders_file,
        BackupTrigger::Auto,
        Some(1),
        "0.0.8",
    )
    .unwrap();
    assert!(b1.pruned_files.is_empty());
    assert_eq!(b2.pruned_files, vec![b1.file_name.clone()]);
    let bounded_list = list_backups(&bounded_dir).unwrap();
    assert_eq!(bounded_list.len(), 1);
    assert!(bounded_list[0].valid && bounded_list[0].file_name == b2.file_name);
    assert_eq!(has_stray_temp(&bounded_dir), None);

    let restore_opts = LocalRestoreOptions {
        restore_config: false,
        create_safety_backup: false,
    };
    let fb = wrap.join("fallback");
    restore_backup_into(
        &b2.path,
        &settings_dir,
        &folders_file,
        &spaces,
        &fb,
        None,
        Some(&bounded_dir),
        restore_opts,
        "0.0.8",
    )
    .unwrap();
    let restored_1 = std::fs::read(space.join("note.md")).unwrap();
    restore_backup_into(
        &b2.path,
        &settings_dir,
        &folders_file,
        &spaces,
        &fb,
        None,
        Some(&bounded_dir),
        restore_opts,
        "0.0.8",
    )
    .unwrap();
    assert_eq!(std::fs::read(space.join("note.md")).unwrap(), restored_1);
    assert_eq!(has_stray_temp(&wrap), None);
}

#[test]
fn encrypted_backend_double_init_is_idempotent() {
    let kdf = KdfParams {
        m_kib: 16 * 1024,
        t_cost: 2,
        p_cost: 1,
    };
    let raw = MemBackend::default();

    let enc_1 =
        EncryptedBackend::with_params(raw.clone(), "idempotent-vault-passphrase", true, kdf)
            .unwrap();
    assert!(enc_1.list_objects().unwrap().is_empty());
    let header_after_1 = raw.get_object(CRYPT_HEADER_KEY).unwrap();
    let header_json_1: serde_json::Value = serde_json::from_slice(&header_after_1).unwrap();
    assert_eq!(header_json_1["v"], 1);
    assert_eq!(header_json_1["alg"], "omn-e2ee-v1");
    assert_eq!(header_json_1["encrypt_filenames"], true);

    enc_1
        .put_object_with_mtime("folder/secret.md", b"confidential v1", Some(1_700_000_000_000))
        .unwrap();
    let raw_keys_after_1 = raw.raw_keys();
    assert_eq!(raw_keys_after_1.len(), 2);
    assert!(raw_keys_after_1.contains(&CRYPT_HEADER_KEY.to_string()));

    let enc_2 =
        EncryptedBackend::with_params(raw.clone(), "idempotent-vault-passphrase", true, kdf)
            .unwrap();
    enc_2.test_connection().unwrap();
    let listed_2 = enc_2.list_objects().unwrap();

    assert_eq!(raw.get_object(CRYPT_HEADER_KEY).unwrap(), header_after_1);
    assert_eq!(listed_2.len(), 1);
    assert_eq!(listed_2[0].key, "folder/secret.md");
    assert_eq!(listed_2[0].mtime_ms, Some(1_700_000_000_000));
    assert_eq!(enc_2.get_object("folder/secret.md").unwrap(), b"confidential v1");

    enc_2
        .put_object_with_mtime("folder/secret.md", b"confidential v1", Some(1_700_000_000_000))
        .unwrap();
    assert_eq!(raw.get_object(CRYPT_HEADER_KEY).unwrap(), header_after_1);
    assert_eq!(raw.raw_keys(), raw_keys_after_1);
    assert_eq!(enc_1.get_object("folder/secret.md").unwrap(), b"confidential v1");
    assert_eq!(enc_2.list_objects().unwrap().len(), 1);
}

#[test]
fn cloud_conflict_save_twice_is_idempotent() {
    let dir = TestDir::new("idemp-cloud-conflict");
    let root_key = "rk-idemp";
    let mut c = Conflict {
        path: "notes/shared.md".into(),
        theirs: b"# Remote Heading\n\nremote body\n".to_vec(),
        theirs_device: "remote-peer-tablet-unique".into(),
        theirs_device_id: "remote-dev-idemp-2".into(),
        regions: vec![Region {
            parent: vec![],
            start: 0,
            len: 1,
            ours: "<p>local line</p>".into(),
            theirs: "<p>remote line</p>".into(),
            head: false,
        }],
        time: 1_700_000_100,
        reverse: false,
        outside: false,
        unkept: false,
    };

    let p1 = conflict::save(&dir, root_key, &c).unwrap();
    let bytes_1 = std::fs::read(&p1).unwrap();
    let loaded_1 = load_conflicts(&dir, root_key, "notes/shared.md");
    assert_eq!(conflict_count(&dir, root_key), 1);
    assert_eq!(loaded_1.len(), 1);

    let p2 = conflict::save(&dir, root_key, &c).unwrap();
    assert_eq!(p1, p2);
    assert_eq!(std::fs::read(&p2).unwrap(), bytes_1);
    assert_eq!(conflict_count(&dir, root_key), 1);
    assert_eq!(all_conflicts(&dir, root_key).len(), 1);
    assert_eq!(load_conflicts(&dir, root_key, "notes/shared.md"), loaded_1);

    c.time = 1_700_000_250;
    let p3 = conflict::save(&dir, root_key, &c).unwrap();
    assert_eq!(p3, p1);
    assert_eq!(conflict_count(&dir, root_key), 1);
    let loaded_3 = load_conflicts(&dir, root_key, "notes/shared.md");
    assert_eq!(loaded_3.len(), 1);
    assert_eq!(loaded_3[0].1.time, 1_700_000_250);
    assert_eq!(has_stray_temp(&dir), None);
}

#[test]
fn sqlite_table_save_twice_and_concurrent_row_preserved() {
    let dir = TestDir::new("idemp-sqlite-table");
    let path = dir.join("database.sqlite");
    let initial = Base::blank_seeded(1_800_000_000_000, 42);
    table_sqlite::create(&path, &initial).unwrap();

    let mut doc = TableDoc::new(table_sqlite::load(&path).unwrap());
    let tid = doc.base.tables[0].id;
    let table_name = doc.base.tables[0].name.clone();
    let col0_name = doc.base.tables[0].fields[0].name.clone();
    let f0 = doc.base.tables[0].fields[0].id;
    let f1 = doc.base.tables[0].fields[1].id;
    let r0 = doc.base.tables[0].records[0].id;
    let r1 = doc.base.tables[0].records[1].id;
    let original_row_count = doc.base.tables[0].records.len();

    assert!(doc.run_in(
        tid,
        vec![
            TableOp::SetCells(vec![
                (r0, f0, Value::Text("row-zero-v1".into())),
                (r1, f1, Value::Text("row-one-v1".into())),
            ]),
            TableOp::SetBodies(vec![(
                r0,
                Some("<title></title><p>Record zero body</p>".into()),
                Some(1_800_000_010_000),
            )]),
        ],
    ));
    assert!(doc.dirty.schema.is_empty());
    assert!(!doc.dirty.rows.is_empty());
    assert!(!doc.dirty.bodies.is_empty());

    table_sqlite::save(&path, &doc.base, &doc.dirty).unwrap();
    let loaded_1 = table_sqlite::load(&path).unwrap();
    let select_rows_sql = format!("SELECT * FROM {} ORDER BY id", sql_ident(&table_name));
    let select_bodies_sql =
        "SELECT table_id, rec_id, body_xml, updated_at FROM _record_bodies ORDER BY table_id, rec_id";
    let (rows_1, bodies_1) = {
        let conn = Connection::open(&path).unwrap();
        (
            query_sql_rows(&conn, &select_rows_sql),
            query_sql_rows(&conn, select_bodies_sql),
        )
    };
    assert_eq!(rows_1.len(), original_row_count);
    assert_eq!(bodies_1.len(), 1);

    table_sqlite::save(&path, &doc.base, &doc.dirty).unwrap();
    let loaded_2 = table_sqlite::load(&path).unwrap();
    let (rows_2, bodies_2) = {
        let conn = Connection::open(&path).unwrap();
        (
            query_sql_rows(&conn, &select_rows_sql),
            query_sql_rows(&conn, select_bodies_sql),
        )
    };
    assert_eq!(loaded_2, loaded_1);
    assert_eq!(rows_2, rows_1);
    assert_eq!(bodies_2, bodies_1);
    assert_eq!(
        loaded_2.table(tid).unwrap().record(r0).unwrap().body_text(),
        Some("<title></title><p>Record zero body</p>")
    );

    doc.dirty = Dirty::default();

    let ext_id: u64 = (100_000u64..)
        .find(|cand| doc.base.tables[0].record(*cand).is_none())
        .unwrap();
    {
        let conn = Connection::open(&path).unwrap();
        let insert_ext_sql = format!(
            "INSERT INTO {} (\"id\", \"_order\", \"_created_at\", \"_updated_at\", \"_created_by\", \"_updated_by\", \"_auto\", {}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            sql_ident(&table_name),
            sql_ident(&col0_name),
        );
        conn.execute(
            &insert_ext_sql,
            rusqlite::params![
                ext_id as i64,
                "zzzzzz",
                "2027-01-15T00:00:00.000Z",
                "2027-01-15T00:00:00.000Z",
                "agent:external",
                "agent:external",
                999i64,
                "external-concurrent-row",
            ],
        )
        .unwrap();
    }

    assert!(doc.set_cells(tid, vec![(r1, f0, Value::Text("local-one-cell-edit".into()))]));
    assert!(doc.dirty.schema.is_empty());
    assert!(!doc.dirty.meta);

    table_sqlite::save(&path, &doc.base, &doc.dirty).unwrap();
    let after_first = table_sqlite::load(&path).unwrap();
    table_sqlite::save(&path, &doc.base, &doc.dirty).unwrap();
    let after_second = table_sqlite::load(&path).unwrap();
    assert_eq!(after_second, after_first);

    let table_after = after_second.table(tid).unwrap();
    assert_eq!(table_after.records.len(), original_row_count + 1);
    assert_eq!(
        table_after.record(r1).unwrap().get(f0),
        &Value::Text("local-one-cell-edit".into())
    );
    let ext_rec = table_after
        .record(ext_id)
        .expect("external SQLite row must survive incremental 1-cell save");
    assert_eq!(
        ext_rec.get(f0),
        &Value::Text("external-concurrent-row".into())
    );
    assert_eq!(
        table_after.record(r0).unwrap().body_text(),
        Some("<title></title><p>Record zero body</p>")
    );
    let conn = Connection::open(&path).unwrap();
    assert_eq!(
        query_sql_rows(&conn, &select_rows_sql).len(),
        original_row_count + 1
    );
    assert_eq!(query_sql_rows(&conn, select_bodies_sql).len(), 1);
}
