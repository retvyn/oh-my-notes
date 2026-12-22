use fdl_core::model::{Document, RichText};
use fdl_core::store::{Device, DocKind, FolderLook, FolderSort, InfoRow, Meta, PageWidth, Settings, Store};
use fdl_core::vfs::TestDir;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn meta_known_fields() -> Vec<String> {
    let src = include_str!("../src/meta.rs");
    let line = src.lines().find(|l| l.contains("const KNOWN:")).expect("const KNOWN in meta.rs");
    let start = line.find("= &[").expect("KNOWN slice start") + 4;
    let end = line.rfind("];").expect("KNOWN slice end");
    let mut out = vec![];
    for part in line[start..end].split(',') {
        let s = part.trim().trim_matches('"');
        if !s.is_empty() {
            out.push(s.to_string());
        }
    }
    out
}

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

#[test]
fn meta_minimal_and_empty_json_backwards_compatibility() {
    match serde_json::from_str::<Meta>("{}") {
        Ok(m) => assert_eq!(m, Meta::default()),
        Err(e) => {
            let msg = e.to_string();
            assert!(msg.contains("missing field `created`") || msg.contains("missing field `modified`"), "unexpected error on empty Meta JSON: {msg}");
        }
    }

    let min: Meta = serde_json::from_str(r#"{"created": 0, "modified": 0}"#).expect("minimal Meta JSON must deserialize");
    assert_eq!(min, Meta::default());
    assert!(min.catalogue_closed);
    assert_eq!(min.info, InfoRow { hidden: false, created: false, modified: true });
    assert_eq!(min.kind, DocKind::Doc);
    assert!(!min.pinned && !min.folder_pinned && !min.reading && !min.refs_hidden && !min.kept && !min.markdown && !min.locked);

    let partial: Meta = serde_json::from_str(r#"{"created": 10, "modified": 20, "root_order": 5, "starred": 77, "width": "full", "unknown_future_field": [1, 2, 3]}"#)
        .expect("partial Meta JSON with unknown fields must deserialize");
    assert_eq!((partial.created, partial.modified), (10, 20));
    assert_eq!(partial.top_order, Some(5));
    assert_eq!(partial.starred, 77);
    assert_eq!(partial.width, Some(PageWidth::Full));
    assert!(partial.catalogue_closed);
    let re = serde_json::to_value(&partial).unwrap();
    assert!(re.get("starred").is_none(), "starred must be skip_serializing");
    assert_eq!(re.get("root_order"), Some(&json!(5)));

    assert_eq!(serde_json::from_str::<InfoRow>("{}").unwrap(), InfoRow::default());
    assert_eq!(serde_json::from_str::<FolderLook>("{}").unwrap(), FolderLook::default());
    assert_eq!(serde_json::from_str::<FolderSort>("{}").unwrap(), FolderSort::default());
    let s: Settings = serde_json::from_str("{}").expect("empty Settings JSON must deserialize");
    assert!(s.look.is_none() && s.sidebar_width.is_none() && s.folder_sorts.is_empty());
    let d: Device = serde_json::from_str(r#"{"id":"dev-1"}"#).expect("minimal Device JSON must deserialize");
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

    let back: Meta = serde_json::from_value(v).unwrap();
    full.pinned_at = 0;
    full.starred = 0;
    assert_eq!(back, full);

    let def = serde_json::to_value(Meta::default()).unwrap();
    let def_obj = def.as_object().unwrap();
    let always_present: BTreeSet<&str> = ["created", "modified", "pinned", "opened", "catalogue_closed"].into();
    let unexpected: Vec<&String> = def_obj.keys().filter(|k| !always_present.contains(k.as_str())).collect();
    assert!(unexpected.is_empty(), "default Meta serialized new default fields (add skip_serializing_if): {unexpected:?}");
}

#[test]
fn meta_serialized_fields_match_known_contract() {
    let known_vec = meta_known_fields();
    let known: BTreeSet<String> = known_vec.iter().cloned().collect();
    assert_eq!(known.len(), known_vec.len(), "duplicate entry in meta::KNOWN: {known_vec:?}");
    assert!(!known.is_empty());

    let serialized: BTreeSet<String> = serde_json::to_value(populated_meta())
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();

    let local_only: BTreeSet<String> = ["folder", "kind", "markdown", "name", "opened", "parent", "rel"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let legacy_skip_serializing: BTreeSet<String> = ["starred"].into_iter().map(str::to_string).collect();

    for f in &local_only {
        assert!(serialized.contains(f), "documented local-only field {f:?} no longer exists on Meta");
        assert!(!known.contains(f), "field {f:?} is in both local_only and meta::KNOWN");
    }
    for f in &legacy_skip_serializing {
        assert!(!serialized.contains(f), "legacy field {f:?} should still be skip_serializing");
        assert!(known.contains(f), "legacy field {f:?} missing from meta::KNOWN");
    }

    let expected_known: BTreeSet<String> = serialized
        .difference(&local_only)
        .cloned()
        .chain(legacy_skip_serializing)
        .collect();

    let missing_from_known: Vec<&String> = expected_known.difference(&known).collect();
    let extra_in_known: Vec<&String> = known.difference(&expected_known).collect();
    assert!(
        missing_from_known.is_empty() && extra_in_known.is_empty(),
        "Meta <-> meta::KNOWN drift! missing from KNOWN: {missing_from_known:?}, extra in KNOWN: {extra_in_known:?}"
    );
}

#[test]
fn store_opens_library_with_minimal_and_forward_compatible_meta_shard() {
    let dir = TestDir::new("omn-meta-compat");
    let mut store = Store::open_at(dir.to_path_buf()).unwrap();
    let id = store.create_from(&Document { title: RichText::plain("Compat"), blocks: vec![], ..Default::default() }).unwrap();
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
    std::fs::write(meta_dir.join("dev-legacy.json"), serde_json::to_vec(&shard).unwrap()).unwrap();

    let mut reopened = Store::open_at(dir.to_path_buf()).unwrap();
    let entries = reopened.list();
    let found = entries.iter().find(|e| e.id == id).expect("document still listed");
    assert_eq!(found.title, "Compat");
    assert!(found.meta.pinned);
    let raw: Value = serde_json::from_slice(&std::fs::read(dir.join(".ohmynote").join("meta").join("dev-legacy.json")).unwrap()).unwrap();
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
    std::fs::write(&future_file, serde_json::to_vec(&json!({"path": target, "future_field": 1})).unwrap()).unwrap();
    assert_eq!(Store::read_remembered_dir(&future_file), Some(target));
}
