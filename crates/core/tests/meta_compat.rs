use fdl_core::model::{Document, RichText};
use fdl_core::store::{
    Device, DocKind, FolderLook, FolderSort, InfoRow, Meta, PageWidth, Settings, Store,
};
use fdl_core::vfs::TestDir;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn populated_meta() -> Meta {
    Meta {
        folder: Some("Work".into()),
        top_order: Some(3),
        created: 1_700_000_000,
        modified: 1_700_000_500,
        pinned: true,
        pin_order: Some("a0".into()),
        pinned_at: 99,
        folder_pinned: true,
        opened: 1_700_000_900,
        width: Some(PageWidth::Wide),
        catalogue_closed: false,
        parent: Some("parent-id".into()),
        order: 7,
        starred: 42,
        reading: true,
        info: InfoRow { hidden: true, created: true, modified: false },
        refs_hidden: true,
        kept: true,
        table_widths: vec![vec![120., 240.]],
        table_nowrap: vec![vec![false, true]],
        table_merges: vec![vec![[0, 0, 2, 1]]],
        table_merge_keys: vec![12345],
        folds: vec!["h1:0".into()],
        wraps: vec!["code:0".into()],
        unwraps: vec!["code:1".into()],
        code_captions: vec![("code:0".into(), "Example".into())],
        markdown: true,
        path: Some("/abs/note.md".into()),
        name: Some("note.md".into()),
        rel: "Work/note.md".into(),
        kind: DocKind::Board,
        locked: true,
    }
}

fn local_only_meta_fields() -> BTreeSet<&'static str> {
    ["folder", "kind", "markdown", "name", "opened", "parent", "rel"]
        .into_iter()
        .collect()
}

fn shard_hex(id: &str) -> String {
    let bucket = sha1_smol::Sha1::from(id.as_bytes()).digest().bytes()[0] & 63;
    format!("{bucket:02x}.json")
}

fn stamped_meta_item(path: &str, sample: &Meta, ts: u64) -> Value {
    let local = local_only_meta_fields();
    let mut item = Map::new();
    let serialized = serde_json::to_value(sample).unwrap();
    for (k, v) in serialized.as_object().unwrap() {
        if local.contains(k.as_str()) {
            continue;
        }
        let val = if k == "path" { Value::String(path.to_owned()) } else { v.clone() };
        item.insert(k.clone(), json!([val, ts]));
    }
    item.insert("path".into(), json!([path, ts]));
    item.insert("future_client_field".into(), json!(["preserved", ts]));
    Value::Object(item)
}

fn assert_persisted_meta_fields_match(actual: &Meta, expected: &Meta, label: &str) {
    let local = local_only_meta_fields();
    let exp_val = serde_json::to_value(expected).unwrap();
    let act_val = serde_json::to_value(actual).unwrap();
    let exp_obj = exp_val.as_object().unwrap();
    let act_obj = act_val.as_object().unwrap();
    let mut skipped: BTreeSet<&str> = local;
    skipped.insert("path");

    for (key, exp_field) in exp_obj {
        if skipped.contains(key.as_str()) {
            continue;
        }
        assert_eq!(
            act_obj.get(key),
            Some(exp_field),
            "{label}: persisted Meta field {key:?} drifted across shard deserialization"
        );
    }
}

#[test]
fn meta_minimal_and_empty_json_backwards_compatibility() {
    match serde_json::from_str::<Meta>("{}") {
        Ok(m) => assert_eq!(m, Meta::default()),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("missing field `created`") || msg.contains("missing field `modified`"),
                "unexpected error on empty Meta JSON: {msg}"
            );
        }
    }

    let min: Meta = serde_json::from_str(r#"{"created": 0, "modified": 0}"#)
        .expect("minimal Meta JSON must deserialize");
    assert_eq!(min, Meta::default());
    assert!(min.catalogue_closed);
    assert_eq!(min.info, InfoRow { hidden: false, created: false, modified: true });
    assert_eq!(min.kind, DocKind::Doc);
    assert!(
        !min.pinned
            && !min.folder_pinned
            && !min.reading
            && !min.refs_hidden
            && !min.kept
            && !min.markdown
            && !min.locked
    );

    let partial: Meta = serde_json::from_str(
        r#"{"created": 10, "modified": 20, "root_order": 5, "starred": 77, "width": "full", "unknown_future_field": [1, 2, 3]}"#,
    )
    .expect("partial Meta JSON with unknown fields must deserialize");
    assert_eq!((partial.created, partial.modified), (10, 20));
    assert_eq!(partial.top_order, Some(5));
    assert_eq!(partial.starred, 77);
    assert_eq!(partial.width, Some(PageWidth::Full));
    assert!(partial.catalogue_closed);
    let re = serde_json::to_value(&partial).unwrap();
    assert!(re.get("starred").is_none(), "starred must be skip_serializing");
    assert_eq!(re.get("root_order"), Some(&json!(5)));

    for (raw, expected) in [
        (r#""standard""#, PageWidth::Standard),
        (r#""wide""#, PageWidth::Wide),
        (r#""full""#, PageWidth::Full),
    ] {
        assert_eq!(serde_json::from_str::<PageWidth>(raw).unwrap(), expected);
    }
    for (raw, expected) in [
        (r#""doc""#, DocKind::Doc),
        (r#""board""#, DocKind::Board),
        (r#""table""#, DocKind::Table),
    ] {
        assert_eq!(serde_json::from_str::<DocKind>(raw).unwrap(), expected);
    }

    assert_eq!(serde_json::from_str::<InfoRow>("{}").unwrap(), InfoRow::default());
    assert_eq!(serde_json::from_str::<FolderLook>("{}").unwrap(), FolderLook::default());
    assert_eq!(serde_json::from_str::<FolderSort>("{}").unwrap(), FolderSort::default());
    let s: Settings = serde_json::from_str("{}").expect("empty Settings JSON must deserialize");
    assert!(s.look.is_none() && s.sidebar_width.is_none() && s.folder_sorts.is_empty());
    let d: Device = serde_json::from_str(r#"{"id":"dev-1"}"#)
        .expect("minimal Device JSON must deserialize");
    assert_eq!((d.id.as_str(), d.name.as_str(), d.platform.as_str()), ("dev-1", "", ""));
}

#[test]
fn meta_round_trips_all_serialized_fields_and_omits_defaults() {
    let mut full = populated_meta();
    let v = serde_json::to_value(&full).unwrap();
    let obj = v.as_object().expect("Meta serializes as JSON object");
    assert!(!obj.contains_key("pinned_at"));
    assert!(!obj.contains_key("starred"));
    assert!(obj.contains_key("root_order") && !obj.contains_key("top_order"));

    for field in local_only_meta_fields() {
        assert!(
            obj.contains_key(field),
            "documented local-only field {field:?} no longer exists on Meta"
        );
    }

    let back: Meta = serde_json::from_value(v).unwrap();
    full.pinned_at = 0;
    full.starred = 0;
    assert_eq!(back, full);

    let def = serde_json::to_value(Meta::default()).unwrap();
    let def_obj = def.as_object().unwrap();
    let always_present: BTreeSet<&str> =
        ["created", "modified", "pinned", "opened", "catalogue_closed"].into();
    let unexpected: Vec<&String> = def_obj
        .keys()
        .filter(|k| !always_present.contains(k.as_str()))
        .collect();
    assert!(
        unexpected.is_empty(),
        "default Meta serialized new default fields (add skip_serializing_if): {unexpected:?}"
    );
}

#[test]
fn meta_all_persisted_fields_deserialize_across_v5_whole_and_v6_sharded_schemas() {
    let dir = TestDir::new("omn-meta-schema-behavior");
    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    let doc_v5 = store
        .create_from(&Document {
            title: RichText::plain("WholeV5"),
            blocks: vec![],
            ..Default::default()
        })
        .unwrap();
    let doc_v6 = store
        .create_from(&Document {
            title: RichText::plain("ShardedV6"),
            blocks: vec![],
            ..Default::default()
        })
        .unwrap();
    let doc_legacy_star = store
        .create_from(&Document {
            title: RichText::plain("LegacyStar"),
            blocks: vec![],
            ..Default::default()
        })
        .unwrap();
    let paths = store.paths();
    let rel_v5 = paths.get(&doc_v5).unwrap().clone();
    let rel_v6 = paths.get(&doc_v6).unwrap().clone();
    let rel_star = paths.get(&doc_legacy_star).unwrap().clone();
    drop(store);

    let sample = populated_meta();
    let ts = fdl_core::time::now_ms() + 120_000;
    let meta_dir = dir.join(".ohmynote").join("meta");
    std::fs::create_dir_all(&meta_dir).unwrap();

    let v5_whole = json!({
        "v": 1,
        "device": { "id": "dev-v5", "name": "Desktop V5", "platform": "macos" },
        "items": {
            doc_v5.as_str(): stamped_meta_item(&rel_v5, &sample, ts),
            doc_legacy_star.as_str(): {
                "path": [rel_star, ts],
                "created": [1700000100, ts],
                "modified": [1700000200, ts],
                "starred": [1700000300, ts],
                "future_client_field": ["keep-legacy", ts]
            }
        }
    });
    std::fs::write(
        meta_dir.join("dev-v5.json"),
        serde_json::to_vec(&v5_whole).unwrap(),
    )
    .unwrap();

    let v6_dir = meta_dir.join("dev-v6");
    std::fs::create_dir_all(&v6_dir).unwrap();
    std::fs::write(
        v6_dir.join("device.json"),
        serde_json::to_vec(&json!({ "id": "dev-v6", "name": "Laptop V6", "platform": "windows" }))
            .unwrap(),
    )
    .unwrap();
    let v6_shard = json!({
        "v": 1,
        "items": {
            doc_v6.as_str(): stamped_meta_item(&rel_v6, &sample, ts)
        }
    });
    std::fs::write(
        v6_dir.join(shard_hex(&doc_v6)),
        serde_json::to_vec(&v6_shard).unwrap(),
    )
    .unwrap();

    let mut reopened = Store::open_at(dir.to_path_buf()).unwrap();
    let entries = reopened.list();
    let found_v5 = entries
        .iter()
        .find(|e| e.id == doc_v5)
        .expect("v5 document listed");
    let found_v6 = entries
        .iter()
        .find(|e| e.id == doc_v6)
        .expect("v6 document listed");
    let found_star = entries
        .iter()
        .find(|e| e.id == doc_legacy_star)
        .expect("legacy starred document listed");

    assert_persisted_meta_fields_match(&found_v5.meta, &sample, "v5 whole-device schema");
    assert_persisted_meta_fields_match(&found_v6.meta, &sample, "v6 sharded schema");
    assert!(
        found_star.meta.pinned && found_star.meta.pinned_at == 1_700_000_300,
        "legacy starred timestamp must promote to pinned on read: {:?}",
        found_star.meta
    );

    let raw_v5: Value =
        serde_json::from_slice(&std::fs::read(meta_dir.join("dev-v5.json")).unwrap()).unwrap();
    assert_eq!(
        raw_v5["items"][&doc_v5]["future_client_field"][0],
        json!("preserved")
    );
    let raw_v6: Value =
        serde_json::from_slice(&std::fs::read(v6_dir.join(shard_hex(&doc_v6))).unwrap()).unwrap();
    assert_eq!(
        raw_v6["items"][&doc_v6]["future_client_field"][0],
        json!("preserved")
    );

    let _ = reopened.set_locked(&doc_v5, false);
    let _ = reopened.set_locked(&doc_v6, false);
}

#[test]
fn store_opens_library_with_minimal_and_forward_compatible_meta_shard() {
    let dir = TestDir::new("omn-meta-compat");
    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    let id = store
        .create_from(&Document {
            title: RichText::plain("Compat"),
            blocks: vec![],
            ..Default::default()
        })
        .unwrap();
    drop(store);

    let meta_dir = dir.join(".ohmynote").join("meta");
    std::fs::create_dir_all(&meta_dir).unwrap();
    let ts = fdl_core::time::now_ms() + 60_000;
    let shard = json!({
        "v": 1,
        "device": { "id": "dev-legacy", "name": "Legacy", "platform": "macos" },
        "items": {
            id.as_str(): {
                "path": ["Compat.xml", ts],
                "created": [1700000100, ts],
                "modified": [1700000200, ts],
                "pinned": [true, ts],
                "future_client_field": ["preserved", ts]
            }
        }
    });
    std::fs::write(
        meta_dir.join("dev-legacy.json"),
        serde_json::to_vec(&shard).unwrap(),
    )
    .unwrap();

    let mut reopened = Store::open_at(dir.to_path_buf()).unwrap();
    let entries = reopened.list();
    let found = entries.iter().find(|e| e.id == id).expect("document still listed");
    assert_eq!(found.title, "Compat");
    assert!(found.meta.pinned);
    let raw: Value = serde_json::from_slice(
        &std::fs::read(dir.join(".ohmynote").join("meta").join("dev-legacy.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["items"][&id]["future_client_field"][0], json!("preserved"));
}

#[test]
fn location_json_empty_and_future_fields_backwards_compatible() {
    let dir = TestDir::new("omn-loc-compat");
    std::fs::create_dir_all(&dir).unwrap();
    let empty_file = dir.join("empty.json");
    std::fs::write(&empty_file, "{}").unwrap();
    assert_eq!(Store::read_remembered_dir(&empty_file), None);

    let target = dir.join("vault");
    std::fs::create_dir_all(&target).unwrap();
    let future_file = dir.join("future.json");
    std::fs::write(
        &future_file,
        serde_json::to_vec(&json!({"path": target, "future_field": 1})).unwrap(),
    )
    .unwrap();
    assert_eq!(Store::read_remembered_dir(&future_file), Some(target));
}
