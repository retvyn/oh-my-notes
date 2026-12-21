use super::common::{M, close, ids, rect, setup};
use fdl_core::board::app_state::AppState;
use fdl_core::board::binding::{NO_BINDING_HOOKS, NoBindingHooks};
use fdl_core::board::bounds::get_common_bounding_box;
use fdl_core::board::consts::*;
use fdl_core::board::display::{DisplayItem, Paint, RenderOpts, element_display};
use fdl_core::board::element_link::*;
use fdl_core::board::embeddable::*;
use fdl_core::board::fractional_index::*;
use fdl_core::board::hyperlink::*;
use fdl_core::board::json::*;
use fdl_core::board::library::*;
use fdl_core::board::mermaid::{Parsed, is_maybe_mermaid_definition, parse_mermaid_to_excalidraw};
use fdl_core::board::mutate::*;
use fdl_core::board::new_element::*;
use fdl_core::board::restore::*;
use fdl_core::board::scene::Scene;
use fdl_core::board::text_measure::{Font, Metrics, TestMeasure, measure_text};
use fdl_core::board::transform::{TransformOpts, convert_to_excalidraw_elements};
use fdl_core::board::types::*;
use fdl_core::board::utils::*;
use fdl_core::board::viewport::{Canvas, Viewport};
use fdl_core::whiteboard::{ApproxMeasure, Board, ImageExport, data_url_bytes};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::rc::Rc;

fn with_json(e: &Element, f: impl FnOnce(&mut Map<String, Value>)) -> Value {
    let mut v = element_to_value(e);
    f(v.as_object_mut().unwrap());
    v
}

fn text_bound(id: &str) -> BoundElement {
    BoundElement { id: id.into(), kind: BoundType::Text }
}

#[test]
fn fractional_indices_sync_move_and_scale() {
    setup();
    assert_eq!(generate_n_keys_between(None, None, 4).unwrap(), ["a0", "a1", "a2", "a3"]);
    let mid = generate_key_between(Some("a0"), Some("a1")).unwrap();
    assert!("a0" < mid.as_str() && mid.as_str() < "a1");
    assert!(generate_key_between(Some("a2"), Some("a1")).is_err());

    let mut els = vec![
        new_element(ElementType::Rectangle, ElementOpts { id: Some("a".into()), index: Some("a2".into()), ..Default::default() }),
        new_element(ElementType::Rectangle, ElementOpts { id: Some("b".into()), index: Some("a1".into()), ..Default::default() }),
        new_element(ElementType::Rectangle, ElementOpts { id: Some("c".into()), index: None, ..Default::default() }),
        new_element(ElementType::Rectangle, ElementOpts { id: Some("d".into()), index: Some("a1".into()), ..Default::default() }),
    ];
    assert!(validate_fractional_indices(&els, false).is_err());
    sync_invalid_indices(&mut els);
    assert!(validate_fractional_indices(&els, false).is_ok());

    let mut moved = els.clone();
    moved.swap(0, 3);
    sync_moved_indices(&mut moved, &[els[3].id.as_str()].into_iter().map(String::from).collect());
    assert!(validate_fractional_indices(&moved, false).is_ok());

    let mut large: Vec<Element> = (0..2000).map(|i| new_element(ElementType::Rectangle, ElementOpts {
        id: Some(format!("e{i}")),
        index: if i % 7 == 0 { Some("a0".into()) } else { None },
        ..Default::default()
    })).collect();
    sync_invalid_indices(&mut large);
    assert!(validate_fractional_indices(&large, false).is_ok());

    let e = rect("m", 0., 0., 10., 10.);
    let m = new_element_with(&e, |x| x.width = 50., false);
    assert_eq!((m.width, m.version), (50., e.version + 1));
    assert_ne!(m.version_nonce, e.version_nonce);
    let same = new_element_with(&e, |x| x.width = 10., false);
    assert_eq!((same.version, same.version_nonce), (e.version, e.version_nonce));
}

#[test]
fn restore_sanitizes_malformed_legacy_and_broken_bindings() {
    setup();
    let plain = RestoreOpts::default();
    let repair = RestoreOpts { repair_bindings: true, ..Default::default() };
    let invisible = RestoreOpts { delete_invisible_elements: true, ..Default::default() };

    assert!(restore_elements(None, None, &plain).is_empty());
    assert!(restore_elements(Some(&Value::Null), None, &plain).is_empty());
    assert!(restore_elements(Some(&Value::Array(vec![json!({"type": "selection"}), json!({"type": "bogus"}), json!(null), json!(3)])), None, &plain).is_empty());

    let tiny = rect("tiny", 0., 0., 0., 0.);
    let out = restore_elements(Some(&Value::Array(vec![element_to_value(&tiny)])), None, &invisible);
    assert!(out[0].is_deleted);

    let huge = with_json(&new_linear_element(ElementOpts { x: 419048829414166., y: 8484., ..Default::default() }, vec![[0., 0.], [10., 10.]], None), |o| {
        o.insert("points".into(), json!([[0, 0], [-302985021938436i64, 0], [-838097658820234i64, 30]]));
    });
    let normal = new_linear_element(ElementOpts::at(0., 0.), vec![[0., 0.], [100., 200.]], None);
    let r = restore_elements(Some(&Value::Array(vec![huge, element_to_value(&normal)])), None, &plain);
    assert_eq!((r[0].is_deleted, r[1].is_deleted), (true, false));

    let bad_pts = with_json(&new_linear_element(ElementOpts { x: 10., y: 20., width: 100., height: 200., ..Default::default() }, vec![[0., 0.], [100., 200.]], None), |o| {
        o.insert("points".into(), json!([[2, 3], null, [null, 4], [5, 7]]));
        o.insert("moveMidPointsWithElement".into(), json!(true));
    });
    let r = restore_elements(Some(&Value::Array(vec![bad_pts])), None, &plain);
    assert_eq!((r[0].points().unwrap(), r[0].x, r[0].y), ([[0., 0.], [3., 4.]].as_slice(), 12., 23.));
    assert!(!element_to_value(&r[0]).as_object().unwrap().contains_key("moveMidPointsWithElement"));

    let fd = with_json(&new_free_draw_element(ElementOpts::at(0., 0.), vec![[0., 0.], [10., 10.]], vec![], true, None), |o| {
        o.insert("points".into(), json!([[0, 0], [null, 10], [20, 20]]));
        o.insert("pressures".into(), json!([0.1, 0.2, 0.4]));
        o.insert("strokeOptions".into(), json!({"variability": "bogus"}));
    });
    let r = restore_elements(Some(&Value::Array(vec![fd])), None, &plain);
    let d = r[0].freedraw().unwrap();
    assert_eq!((d.points.as_slice(), d.pressures.as_slice(), d.stroke_options.variability), ([[0., 0.], [20., 20.]].as_slice(), [0.1, 0.4].as_slice(), StrokeVariability::Variable));

    let legacy_text = with_json(&new_text_element(TextOpts { text: "hi".into(), ..Default::default() }, ElementOpts::at(0., 0.), M), |o| {
        for k in ["fontSize", "fontFamily", "lineHeight"] { o.remove(k); }
        o.insert("font".into(), json!("20px Virgil"));
        o.insert("height".into(), json!(50));
        o.insert("baseFontSize".into(), json!(1e20));
    });
    let td = restore_elements(Some(&Value::Array(vec![legacy_text])), None, &plain)[0].text().unwrap().clone();
    assert_eq!((td.font_size, td.font_family, td.line_height, td.base_font_size), (20., font_family::VIRGIL, 2.5, Some(STICKY_NOTE_MAX_FONT_SIZE)));

    let legacy_arrow = with_json(&new_arrow_element(ElementOpts::at(0., 0.), vec![[0., 0.], [10., 10.]], None, None, false, None), |o| {
        o.insert("startArrowhead".into(), json!("crowfoot_one"));
        o.insert("endArrowhead".into(), json!("crowfoot_one_or_many"));
    });
    let al = restore_elements(Some(&Value::Array(vec![legacy_arrow])), None, &plain)[0].linear().unwrap().clone();
    assert_eq!((al.start_arrowhead, al.end_arrowhead), (Some(Arrowhead::CardinalityOne), Some(Arrowhead::CardinalityOneOrMany)));

    let sticky = with_json(&new_sticky_note_element(ElementOpts { id: Some("sn".into()), width: 250., height: 250., ..Default::default() }, Some(250.)), |o| {
        o.insert("strokeColor".into(), json!("transparent"));
    });
    let sticky_label = new_text_element(TextOpts { text: "hi".into(), container_id: Some("sn".into()), ..Default::default() }, ElementOpts { id: Some("sl".into()), stroke_color: "#e03131".into(), ..Default::default() }, M);
    let sr = restore_elements(Some(&Value::Array(vec![sticky, element_to_value(&sticky_label)])), None, &repair);
    assert_eq!(sr.iter().find(|e| e.id == "sn").unwrap().stroke_color, "#e03131");
    assert_eq!(sr.iter().find(|e| e.id == "sl").unwrap().text().unwrap().base_font_size, Some(DEFAULT_FONT_SIZE));

    let mut c = rect("c", 0., 0., 100., 100.);
    c.index = Some("b2f".into());
    c.bound_elements = Some(vec![text_bound("l"), text_bound("missing")]);
    let mut l = new_text_element(TextOpts { text: "hi".into(), container_id: Some("c".into()), ..Default::default() }, ElementOpts { id: Some("l".into()), index: Some("b2a".into()), ..Default::default() }, M);
    l.index = Some("b2a".into());
    let orphan = new_text_element(TextOpts { text: "x".into(), container_id: Some("gone".into()), ..Default::default() }, ElementOpts { id: Some("o".into()), ..Default::default() }, M);
    let rep = restore_elements(Some(&Value::Array(vec![element_to_value(&l), element_to_value(&c), element_to_value(&orphan)])), None, &repair);
    assert_eq!(rep[0].id, "c");
    assert_eq!(rep[1].id, "l");
    assert!(rep[1].index > rep[0].index);
    assert_eq!(rep[0].bound_elements, Some(vec![text_bound("l")]));
    assert_eq!(rep.iter().find(|e| e.id == "o").unwrap().container_id(), None);

    let a = restore_app_state(Some(&json!({"gridSize": 7.6, "gridStep": 500, "gridModeEnabled": true, "viewBackgroundColor": "#000", "lockedMultiSelections": {"g1": true, "g2": false}})), None);
    assert_eq!(a, ExportedAppState { view_background_color: "#000".into(), grid_size: 8., grid_step: 100., grid_mode_enabled: true, locked_multi_selections: ["g1".to_string()].into() });
    assert_eq!(restore_app_state(Some(&json!({"gridSize": "x"})), None), ExportedAppState::default());

    assert!(is_transparent("transparent") && is_transparent("#ffffff00") && is_transparent("rgba(1, 2, 3, 0)") && !is_transparent("#ffffff"));
    assert_eq!(normalize_fixed_point(Some([11., -20.])), [10., -10.]);
    assert_eq!(hash_string("abc"), 193485963);
    for (v, s) in [(10., "10"), (1e21, "1e+21"), (1e-7, "1e-7"), (-0., "0"), (f64::MAX, "1.7976931348623157e+308")] { assert_eq!(js_number(v), s); }
    assert_eq!(measure_text(&TestMeasure, "ab\n\nabc", Font::new(20., 5), 1.25), Metrics { width: 30., height: 75. });
}

#[test]
fn excalidraw_files_scenes_and_all_element_kinds_round_trip() {
    setup();
    let all_fx = include_str!("../fixtures/board/all-elements.excalidraw");
    let data = load_file(all_fx, &RestoreOpts::load()).unwrap();
    assert_eq!(data.elements.len(), 11);
    assert_eq!(data.elements[0].extra.get("customFlag"), Some(&json!({"nested": [1, 2.5, "x"]})));
    assert_eq!(data.elements[7].image().unwrap().scale, [1., -1.]);
    assert_eq!(data.app_state.view_background_color, "#f8f9fa");
    let written = serialize_as_json(&data.elements, &data.app_state, &data.files, "https://excalidraw.com");
    let again = load_file(&written, &RestoreOpts::load()).unwrap();
    assert_eq!(again, data);
    assert_eq!(serialize_as_json(&again.elements, &again.app_state, &again.files, "https://excalidraw.com"), written);
    let scene = serialize_scene(&data.elements, &data.files, &Default::default());
    let back = load_scene(&scene, &RestoreOpts::load()).unwrap();
    assert_eq!((back.elements, back.files), (data.elements.clone(), data.files.clone()));

    let mut els: Vec<Element> = [ElementType::Rectangle, ElementType::Diamond, ElementType::Ellipse, ElementType::Text, ElementType::Line, ElementType::Arrow,
        ElementType::FreeDraw, ElementType::Image, ElementType::Frame, ElementType::MagicFrame, ElementType::Embeddable, ElementType::Iframe, ElementType::StickyNote]
        .iter().map(|&ty| match ty {
            ElementType::Text => new_text_element(TextOpts { text: "hi".into(), ..Default::default() }, ElementOpts::at(0., 0.), M),
            ElementType::Line => new_linear_element(ElementOpts::at(0., 0.), vec![[0., 0.], [10.5, -3.25], [20., 1e-7]], None),
            ElementType::Arrow => new_arrow_element(ElementOpts::at(0., 0.), vec![[0., 0.], [10.5, -3.25], [20., 1e-7]], None, Some(Arrowhead::Arrow), false, None),
            ElementType::FreeDraw => new_free_draw_element(ElementOpts::at(0., 0.), vec![[0., 0.], [10., 10.]], vec![], true, None),
            ElementType::Image => new_image_element(ElementOpts::at(0., 0.), None, Some("f".into()), None, None),
            ElementType::Frame => new_frame_element(ElementOpts::at(0., 0.), Some("F".into())),
            ElementType::MagicFrame => new_magic_frame_element(ElementOpts::at(0., 0.), Some("M".into())),
            ElementType::Embeddable => new_embeddable_element(ElementOpts::at(0., 0.)),
            ElementType::Iframe => new_iframe_element(ElementOpts::at(0., 0.)),
            ElementType::StickyNote => new_sticky_note_element(ElementOpts::at(0., 0.), Some(250.)),
            _ => new_element(ty, ElementOpts { width: 100., height: 100., ..Default::default() }),
        }).collect();
    els.push(new_arrow_element(ElementOpts { width: 50., height: 50., ..Default::default() }, vec![[0., 0.], [0., 25.], [50., 25.], [50., 50.]],
        Some(Arrowhead::Diamond), Some(Arrowhead::CardinalityZeroOrMany), true, Some(vec![FixedSegment { start: [0., 25.], end: [50., 25.], index: 2 }])));
    let s1 = serialize_scene(&els, &Default::default(), &Default::default());
    let r1 = load_scene(&s1, &RestoreOpts { repair_bindings: true, ..Default::default() }).unwrap().elements;
    let s2 = serialize_scene(&r1, &Default::default(), &Default::default());
    assert_eq!(load_scene(&s2, &RestoreOpts { repair_bindings: true, ..Default::default() }).unwrap().elements, r1);
}

#[test]
fn whiteboard_interop_clipboard_inline_files_and_svg_export() {
    let com = include_str!("../fixtures/board/excalidraw-com.excalidraw");
    let b = Board::from_file(com).unwrap();
    assert_eq!(b.elements.len(), 8);
    assert!(b.app.grid_mode_enabled && b.app.view_background_color == "#fff9db");
    let out = b.file_json();
    assert_eq!(Board::from_file(&out).unwrap(), b);
    assert_eq!(Board::from_scene(&b.scene_json(), 300.).unwrap().elements, b.elements);

    let mut doc_b = Board::default();
    doc_b.app.view_background_color = "#e7f5ff".into();
    doc_b.app.grid_mode_enabled = true;
    assert_eq!(Board::from_scene(&doc_b.scene_json(), 360.).unwrap(), doc_b);

    let clip = r#"{"type":"excalidraw/clipboard","elements":[{"id":"r","type":"rectangle","x":10,"y":20,"width":30,"height":40}],"files":{}}"#;
    assert_eq!(Board::from_clipboard(clip).unwrap().elements[0].x, 10.);
    assert_eq!(Board::from_clipboard(com).unwrap().files.len(), 2);
    for bad in ["hello", "{\"a\":1}", "{\"type\":\"excalidraw/clipboard\",\"elements\":[]}", "[1,2]"] { assert!(Board::from_clipboard(bad).is_none()); }

    let dir = fdl_core::vfs::TestDir::new("fdl-board-inline");
    std::fs::create_dir_all(dir.join(".assets")).unwrap();
    std::fs::write(dir.join(".assets/p.png"), b"\x89PNGfake").unwrap();
    let mut ib = Board::default();
    ib.files.insert("a".into(), FileData { id: "a".into(), mime_type: "image/png".into(), data_url: None, path: Some(".assets/p.png".into()), created: 1, last_retrieved: None, version: None, extra: Default::default() });
    let copy = ib.with_inline_files(&dir, true);
    assert_eq!(copy.files["a"].data_url.as_deref(), Some("data:image/png;base64,iVBOR2Zha2U="));
    assert!(ib.with_inline_files(&dir, false).files["a"].path.is_none());
    assert_eq!(data_url_bytes("data:image/png;base64,iVBOR2Zha2U="), Some((b"\x89PNGfake".to_vec(), "png")));
    assert!(data_url_bytes("data:text/html;base64,PHN2Zy8+").is_none());

    let all = Board::from_file(include_str!("../fixtures/board/all-elements.excalidraw")).unwrap();
    let m = ApproxMeasure;
    let plain = all.export_svg(&m, &ImageExport::default());
    let clear = all.export_svg(&m, &ImageExport { background: false, ..Default::default() });
    let dark = all.export_svg(&m, &ImageExport { dark: true, ..Default::default() });
    assert!(plain.contains(r##"fill="#f8f9fa""##) && !clear.contains(r#"<rect x="0" y="0""#) && !dark.contains(r##"fill="#f8f9fa""##));
    let embedded = all.export_svg(&m, &ImageExport { embed_scene: true, ..Default::default() });
    let back = load_from_blob(embedded.as_bytes(), "image/svg+xml", "", None, None, &RestoreOpts::load()).unwrap();
    assert_eq!(back.elements.len(), all.elements.len());
}

#[test]
fn link_sanitization_hit_testing_popovers_and_element_links() {
    for bad in ["javascript://%0aalert(document.domain)", "  javascript:alert(1) ", "\u{0}java\tscript:x"] {
        assert!(!normalize_link(bad).to_lowercase().starts_with("javascript:"), "{bad}");
    }
    assert_eq!(normalize_link("https://a.b/\"c\""), "https://a.b/&quot;c&quot;");
    for ok in ["ola", "https://www.excalidraw.com", "/ola", "ohmynotes://open?doc=d&element=Xk_9", "ohmynote://open?doc=d&element=Xk_9"] {
        assert_eq!(normalize_link(ok), ok);
    }

    let linked = |id: &str, url: &str| { let mut e = rect(id, 0., 0., 100., 50.); e.link = Some(url.into()); e };
    let e = linked("a", "https://excalidraw.com");
    assert!(close(get_link_handle_from_coords([0., 0., 100., 50.], 0., 1.)[0], 102., 1e-9));
    let scene = Scene::new(vec![e.clone()]);
    let mut app = AppState::default();
    assert!(is_point_hitting_link(&e, &scene, &app, [108., -8.], false, false));
    assert!(!is_point_hitting_link(&e, &scene, &app, [50., 25.], false, false));
    assert!(is_point_hitting_link(&e, &scene, &app, [50., 25.], true, false));
    app.selected_element_ids.insert("a".into());
    assert!(!is_point_hitting_link(&e, &scene, &app, [108., -8.], false, false));

    let below = linked("below", "https://a.example");
    let above = linked("above", "https://b.example");
    let cover = rect("cover", 100., -20., 30., 30.);
    let s2 = Scene::new(vec![below.clone(), above.clone(), cover.clone()]);
    assert_eq!(get_element_link_at_position(&[&below, &above], &s2, &AppState::default(), [108., -8.], None, false).map(|x| x.id.as_str()), Some("above"));
    assert_eq!(get_element_link_at_position(&[&below, &above, &cover], &s2, &AppState::default(), [108., -8.], Some(&cover), false), None);

    let (v, c) = (Viewport { scroll_x: 10., scroll_y: 0., zoom: 1. }, Canvas { offset_left: 50., offset_top: 20., width: 1000., height: 800. });
    let e100 = { let mut x = rect("a", 0., 100., 100., 50.); x.link = Some("https://excalidraw.com".into()); x };
    assert!(!should_hide_link_popup(&e100, &Scene::new(vec![e100.clone()]), v, c, [110., 145.]));
    assert!(should_hide_link_popup(&e100, &Scene::new(vec![e100.clone()]), v, c, [110., 420.]));
    assert_eq!(get_context_menu_label(&[&cover]), LinkLabel::Create);
    assert_eq!(get_context_menu_label(&[&e]), LinkLabel::Edit);
    let get = |id: &str| [&e, &cover].into_iter().find(|x| x.id == id);
    assert_eq!(link_popup_for_selection(None, &ids(&[]), &ids(&["a"]), get), Some(LinkPopup::Info));
    assert_eq!(link_popup_for_selection(Some(LinkPopup::Info), &ids(&["a"]), &ids(&["a", "cover"]), get), None);

    let embedded = BoardPlace { top: None, doc: "a1b2-c3".into(), block: Some("#3~k7f2".into()) };
    let url = element_link(&embedded, "Xk_9-aB");
    assert_eq!(parse_element_link(&url), Some(ElementLink::Board { place: embedded, element: "Xk_9-aB".into() }));
    assert_eq!(parse_element_link("https://excalidraw.com/?element=Xk_9#json=1,2"), Some(ElementLink::Web("Xk_9".into())));
    for no in ["ohmynotes://open?doc=d", "https://excalidraw.com/", "ftp://e.com/?element=x", "ohmynotes://open?doc=d&element=a%20b"] {
        assert!(parse_element_link(no).is_none(), "{no}");
    }
    let mut g1 = rect("g1", 0., 0., 10., 10.);
    g1.group_ids = vec!["grp".into()];
    let mut g2 = rect("g2", 20., 0., 10., 10.);
    g2.group_ids = vec!["grp".into()];
    assert!(can_create_link_from_elements(&[&g1, &g2]) && !can_create_link_from_elements(&[&g1, &cover]));
    assert_eq!(get_elements_from_id(&[g1, g2], "grp").len(), 2);
}

#[test]
fn library_parsing_round_trip_insert_grid_and_filtering() {
    let fx = include_str!("../fixtures/fixture_library.excalidrawlib");
    let v1 = parse_library_json(fx, LibraryStatus::Unpublished).unwrap();
    assert_eq!((v1.len(), v1[0].elements[0].id.as_str(), v1[0].elements[0].width), (1, "A", 50.));
    assert!(matches!(parse_library_json("nope", LibraryStatus::Unpublished), Err(LibraryError::Json(_))));
    assert_eq!(parse_library_json(r#"{"type":"excalidraw","version":2,"elements":[]}"#, LibraryStatus::Unpublished), Err(LibraryError::Invalid));

    let mk = |id: &str, elements: Vec<Element>| LibraryItem { id: id.into(), status: LibraryStatus::Unpublished, elements, created: 1, name: None, extra: Default::default() };
    let mut a = mk("item-a", vec![rect("r1", 10., 20., 100., 50.)]);
    a.name = Some("Café table".into());
    a.status = LibraryStatus::Published;
    let b = mk("item-b", vec![rect("r2", 0., 0., 10., 10.), rect("r3", 20., 0., 10., 10.)]);
    let s = serialize_library_as_json(&[a.clone(), b.clone()], "https://github.com/retvyn/oh-my-notes");
    let back = parse_library_json(&s, LibraryStatus::Unpublished).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(serialize_library_as_json(&back, "https://github.com/retvyn/oh-my-notes"), serialize_library_as_json(&parse_library_json(&serialize_library_as_json(&back, "https://github.com/retvyn/oh-my-notes"), LibraryStatus::Unpublished).unwrap(), "https://github.com/retvyn/oh-my-notes"));

    let a2 = mk("a2", a.elements.clone());
    assert_eq!(merge_library_items(std::slice::from_ref(&a), &[b.clone(), a2]).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["item-b", "item-a"]);
    assert_eq!(library_disabled_type(&[new_image_element(ElementOpts::at(0., 0.), None, Some("f".into()), None, None)]), Some(ElementType::Image));
    assert_eq!(filter_library_items(&[a.clone(), b], "cafe").iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["item-a"]);

    let raw = r#"{"type":"excalidrawlib","version":2,"libraryItems":[{"id":"i0","status":"unpublished","created":0,"name":"t","elements":[
        {"type":"rectangle","id":"r1","x":0,"y":0,"width":100,"height":100,"boundElements":[{"type":"text","id":"t1"},{"type":"arrow","id":"a1"}]},
        {"type":"text","id":"t1","x":10,"y":40,"width":30,"height":25,"text":"ola","originalText":"ola","fontSize":20,"fontFamily":5,"containerId":"r1"},
        {"type":"arrow","id":"a1","x":50,"y":200,"width":0,"height":100,"points":[[0,0],[0,-100]],"endBinding":{"elementId":"r1","fixedPoint":[0.5,1],"mode":"orbit"}}]}]}"#;
    let items = parse_library_json(raw, LibraryStatus::Unpublished).unwrap();
    let els = distribute_library_items_on_square_grid(&duplicate_for_insert(&items, &NoBindingHooks));
    let (nr, nt, na) = (els.iter().find(|e| e.ty() == ElementType::Rectangle).unwrap(), els.iter().find(|e| e.ty() == ElementType::Text).unwrap(), els.iter().find(|e| e.ty() == ElementType::Arrow).unwrap());
    assert!(nr.id != "r1" && nt.container_id() == Some(nr.id.as_str()) && na.linear().unwrap().end_binding.as_ref().unwrap().element_id == nr.id);

    let g = distribute_library_items_on_square_grid(&[mk("1", vec![rect("1", 0., 0., 100., 100.)]), mk("2", vec![rect("2", -100., -50., 100., 80.)]), mk("3", vec![rect("3", 0., 0., 40., 50.)]), mk("4", vec![rect("4", 0., 0., 50., 50.), rect("5", 40., 0., 70., 100.)])]);
    assert_eq!(g.len(), 5);
    assert!(get_common_bounding_box(g.iter(), &array_to_map(&g)).width >= 200.);
    let (sel, last) = toggle_item_selection(&["a", "b", "c", "d"], &[], None, "b", false);
    assert_eq!(toggle_item_selection(&["a", "b", "c", "d"], &sel, last.as_deref(), "d", true).0, ["b", "c", "d"]);
}

#[test]
fn mermaid_parsing_conversion_and_redos_safety() {
    for ok in ["flowchart LR\nA-->B", "%%{}%% flowchart", "---\ntitle: A\n---\nflowchart TD\nA-->B", "swimlane-beta LR\n  subgraph S"] {
        assert!(is_maybe_mermaid_definition(ok), "{ok}");
    }
    for no in ["graphs", "this flowchart", "%% flowchart", "---\nflowchart"] {
        assert!(!is_maybe_mermaid_definition(no), "{no}");
    }
    let pathological = format!("{:x<50}\n", "%%{").repeat(20_000);
    let t = std::time::Instant::now();
    assert!(!is_maybe_mermaid_definition(&pathological));
    assert!(t.elapsed().as_millis() < 500);

    let Ok(Parsed::Elements(v)) = parse_mermaid_to_excalidraw("flowchart TD\n subgraph S [Group]\n A([Stadium]) -->|go| B{ok?}\n end\n B -.-> C((Circle))\n", Rc::new(TestMeasure)) else { panic!() };
    let els = convert_to_excalidraw_elements(&v, &TransformOpts { regenerate_ids: true, measure: &TestMeasure, hooks: &NO_BINDING_HOOKS }).unwrap();
    assert!(els.iter().any(|e| e.ty() == ElementType::Diamond) && els.iter().any(|e| e.ty() == ElementType::Ellipse));
    assert!(els.iter().filter(|e| e.ty() == ElementType::Arrow).all(|a| a.elbow().is_some()));
    let Ok(Parsed::Image { svg, width, height }) = parse_mermaid_to_excalidraw("sequenceDiagram\n A->>B: hi", Rc::new(TestMeasure)) else { panic!() };
    assert!(svg.starts_with("<svg") && !svg.contains("var(") && width > 0. && height > 0.);
    assert!(parse_mermaid_to_excalidraw("flowchart LR\n A -->", Rc::new(TestMeasure)).is_err());
}

#[test]
fn embeddable_url_validation_cards_and_round_trip() {
    let fx: Value = serde_json::from_str(include_str!("../fixtures/board/embed.json")).unwrap();
    for l in fx["links"].as_array().unwrap() {
        let url = l["url"].as_str().unwrap();
        let ours = get_embed_link(Some(url));
        assert_eq!(embeddable_url_validator(Some(url)), l["validated"].as_bool().unwrap(), "{url}");
        if !url.is_empty() { assert_eq!(parse_youtube_like_timestamp(url), l["timestamp"].as_u64().unwrap(), "{url}"); }
        let Some(e) = l["embed"].as_object() else { assert!(ours.is_none(), "{url}"); continue };
        let ours = ours.unwrap();
        assert_eq!((ours.link.as_deref(), ours.intrinsic_size, ours.error, ours.allow_same_origin),
            (e["link"].as_str(), (e["intrinsicSize"]["w"].as_f64().unwrap(), e["intrinsicSize"]["h"].as_f64().unwrap()), e["error"].as_bool().unwrap(), e["allowSameOrigin"].as_bool().unwrap()), "{url}");
    }
    for c in fx["codes"].as_array().unwrap() {
        assert_eq!(maybe_parse_embed_src(c["code"].as_str().unwrap()), c["src"].as_str().unwrap());
    }
    assert!(get_embed_link(Some("https://youtu.be/dQw4w9WgXcQ?t=1h2m3s")).unwrap().link.unwrap().contains("start=3723"));
    assert_eq!(get_embed_link(Some("https://drive.google.com/open?id=1AbCdEfGhIjKlMnOpQrStUvWxYz123456")).unwrap().link.unwrap(), "https://drive.google.com/file/d/1AbCdEfGhIjKlMnOpQrStUvWxYz123456/preview");
    assert_eq!(embeddable_urls_from_paste("https://youtu.be/abc\n\n https://vimeo.com/123 ", false), vec!["https://youtu.be/abc", "https://vimeo.com/123"]);
    assert!(embeddable_urls_from_paste("https://example.com/", false).is_empty());

    let (e, err) = new_embeddable_for_link("https://www.youtube.com/watch?v=abc", 10., 20., &AppState::default()).unwrap();
    assert!(!err && shows_card(&e) && link_to_open(&e).as_deref() == Some("https://www.youtube.com/watch?v=abc"));
    let d = element_display(&e, &Scene::default(), &TestMeasure, &RenderOpts::default()).unwrap();
    assert!(matches!(&d.items[0], DisplayItem::Path { fill: Some(f), .. } if f.paint == Paint::Neutral(fdl_core::board::display::Neutral::Surface)));

    let empty = new_embeddable_element(ElementOpts { width: 400., height: 400., ..ElementOpts::at(0., 0.) });
    let (r, toast) = action_set_embed_link(std::slice::from_ref(&empty), &AppState::default(), &empty.id, "https://example.com");
    assert_eq!(toast, Some(EmbedToast::UnableToEmbed));
    assert_eq!(r.elements.unwrap()[0].link.as_deref(), Some("https://example.com"));

    let u = Url::parse("HTTPS://User:pw@WWW.Example.com:8080/a/b?t=1%32+3#frag").unwrap();
    assert_eq!((u.scheme.as_str(), u.hostname.as_str(), u.param("t").as_deref()), ("https", "www.example.com", Some("12 3")));
    assert_eq!(encode_uri_component("a b/c?é"), "a%20b%2Fc%3F%C3%A9");

    let mut e2 = e;
    e2.extra.insert("validated".into(), json!(true));
    let els = vec![e2, new_iframe_element(ElementOpts { width: 300., height: 200., ..ElementOpts::at(600., 0.) }), new_magic_frame_element(ElementOpts { width: 400., height: 300., ..ElementOpts::at(0., 400.) }, Some("Mock".into()))];
    let written = serialize_as_json(&els, &AppState::default().for_export(), &BTreeMap::new(), "https://excalidraw.com");
    let back = load_file(&written, &RestoreOpts::load()).unwrap();
    assert_eq!(back.elements.len(), 3);
    assert!(back.elements.iter().all(|el| !element_display(el, &Scene::default(), &TestMeasure, &RenderOpts::default()).unwrap().items.is_empty()));
}
