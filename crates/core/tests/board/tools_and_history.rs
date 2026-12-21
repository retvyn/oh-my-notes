use super::common::{M, close, ids, line, rect, setup, shape};
use fdl_core::board::app_state::AppState;
use fdl_core::board::binding::NO_BINDING_HOOKS;
use fdl_core::board::bucket_fill::*;
use fdl_core::board::clipboard::*;
use fdl_core::board::crop::*;
use fdl_core::board::encode::*;
use fdl_core::board::eraser::*;
use fdl_core::board::handles::HandleType;
use fdl_core::board::history::*;
use fdl_core::board::image::*;
use fdl_core::board::lasso::*;
use fdl_core::board::math::Point;
use fdl_core::board::new_element::*;
use fdl_core::board::restore::{RestoreOpts, restore_elements};
use fdl_core::board::scene::Scene;
use fdl_core::board::snapping::*;
use fdl_core::board::transform::{TransformOpts, convert_to_excalidraw_elements};
use fdl_core::board::types::*;
use fdl_core::board::utils::array_to_map;
use rustc_hash::FxHashSet;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

struct Ed { scene: Scene, app: AppState, store: Store, history: History }
impl Ed {
    fn new() -> Self { setup(); Self { scene: Scene::default(), app: AppState::default(), store: Store::default(), history: History::default() } }
    fn capture(&mut self, f: impl FnOnce(&mut Self)) {
        f(self);
        let els = self.scene.elements_including_deleted().to_vec();
        self.store.schedule_capture();
        let incs = self.store.commit(Some(&els), Some(&self.app));
        self.history.record_increments(&incs);
    }
    fn remote(&mut self, els: Vec<Element>) {
        self.scene.replace_all_elements(els.clone());
        self.store.schedule_action(CaptureUpdateAction::Never);
        let _ = self.store.commit(Some(&els), Some(&self.app));
    }
    fn undo(&mut self) {
        let els = self.scene.elements_including_deleted().to_vec();
        let mut hooks = NoHooks;
        if let Some((e, a)) = self.history.undo(&mut self.store, &els, &self.app, &mut hooks) {
            self.scene.replace_all_elements(e);
            self.app = a;
            let _ = self.store.commit(None, None);
        }
    }
    fn redo(&mut self) {
        let els = self.scene.elements_including_deleted().to_vec();
        let mut hooks = NoHooks;
        if let Some((e, a)) = self.history.redo(&mut self.store, &els, &self.app, &mut hooks) {
            self.scene.replace_all_elements(e);
            self.app = a;
            let _ = self.store.commit(None, None);
        }
    }
}

#[test]
fn history_undo_redo_squashing_and_remote_reconciliation() {
    let mut ed = Ed::new();
    ed.remote(vec![rect("init", 0., 0., 50., 50.)]);
    assert!(ed.history.is_undo_stack_empty());

    ed.capture(|e| { e.scene.insert_element(rect("r1", 10., 0., 100., 50.)); e.app.selected_element_ids = ids(&["r1"]); });
    ed.capture(|e| { e.scene.mutate_element("r1", true, |x| x.background_color = "#ffc9c9".into()); });
    ed.capture(|e| { e.scene.mutate_element("r1", true, |x| x.background_color = "#a5d8ff".into()); });
    assert_eq!(ed.history.undo_stack.len(), 3);

    let mut rem = ed.scene.elements_including_deleted().to_vec();
    rem[1].stroke_color = "#fab005".into();
    rem.push(rect("peer", 300., 0., 40., 40.));
    ed.remote(rem);

    ed.undo();
    assert_eq!(ed.scene.get_element("r1").unwrap().background_color, "#ffc9c9");
    assert_eq!(ed.scene.get_element("r1").unwrap().stroke_color, "#fab005");
    assert!(ed.scene.get_element("peer").is_some());

    ed.redo();
    assert_eq!(ed.scene.get_element("r1").unwrap().background_color, "#a5d8ff");

    let mut rem_del = ed.scene.elements_including_deleted().to_vec();
    rem_del[1].is_deleted = true;
    ed.remote(rem_del);
    ed.undo();
    assert!(ed.scene.get_element("r1").unwrap().is_deleted);
    assert!(ed.history.is_undo_stack_empty());

    ed.capture(|e| { e.app.name = Some("Board A".into()); e.app.view_background_color = "#000".into(); });
    ed.undo();
    assert_eq!((ed.app.name.as_deref(), ed.app.view_background_color.as_str()), (None, "#ffffff"));
    ed.redo();
    assert_eq!((ed.app.name.as_deref(), ed.app.view_background_color.as_str()), (Some("Board A"), "#000"));
}

#[test]
fn lasso_fixture_and_box_selection_modes() {
    let fx: Vec<Value> = serde_json::from_str(include_str!("../fixtures/board/lasso.json")).unwrap();
    let pts = |v: &Value| v.as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect::<Vec<Point>>();
    let run = |els: &[Element], start: Point, rel: &[Point], mode: BoxSelectionMode| {
        let mut path = vec![start];
        path.extend(rel.iter().map(|p| [start[0] + p[0], start[1] + p[1]]));
        let map = array_to_map(els);
        let segs = elements_segments(els, &map);
        let got = get_lasso_selected_element_ids(&LassoQuery { lasso_path: &path, elements: els, scene: els, map: &map, segments: &segs, simplify_distance: None, mode });
        LassoTrail::default().select_elements_from_ids(&got, els, &BTreeSet::new(), None)
    };
    let els0 = restore_elements(Some(&fx[0]), None, &RestoreOpts::default());
    assert_eq!(run(&els0, [-533., 611.], &pts(&fx[1]), BoxSelectionMode::Overlap).selected_element_ids.len(), 0);
    assert_eq!(run(&els0, [-311., 50.], &pts(&fx[2]), BoxSelectionMode::Overlap).selected_element_ids.len(), 3);
    assert_eq!(run(&els0, [112., -190.], &pts(&fx[3]), BoxSelectionMode::Overlap).selected_element_ids.len(), 4);
    assert!(run(&els0, [62., -200.], &pts(&fx[4]), BoxSelectionMode::Overlap).selected_linear_element.is_some());
    let els5 = restore_elements(Some(&fx[5]), None, &RestoreOpts::default());
    assert_eq!(run(&els5, [-352., -64.], &pts(&fx[6]), BoxSelectionMode::Overlap).selected_element_ids.len(), 1);
    let els7 = restore_elements(Some(&fx[7]), None, &RestoreOpts::default());
    assert_eq!(run(&els7, [117., 463.], &pts(&fx[8]), BoxSelectionMode::Overlap).selected_element_ids.len(), 16);

    let two = vec![rect("r1", 100., 100., 50., 50.), rect("r2", 300., 300., 50., 50.)];
    let loop_p = [[0., 0.], [100., 0.], [240., 240.], [240., 320.], [0., 320.], [0., 0.]];
    assert_eq!(run(&two, [80., 80.], &loop_p, BoxSelectionMode::Overlap).selected_element_ids.len(), 2);
    assert_eq!(run(&two, [80., 80.], &loop_p, BoxSelectionMode::Contain).selected_element_ids.len(), 1);
}

#[test]
fn eraser_snapping_crop_encode_clipboard_and_skeleton_tools() {
    setup();
    let r = rect("r", 0., 0., 100., 100.);
    let mut locked = rect("l", 120., 0., 100., 100.);
    locked.locked = true;
    let els = vec![r, locked];
    let mut eraser = EraserTrail::default();
    eraser.start_path(-10., 50.);
    let hit = eraser.add_point_to_path(180., 50., false, &els, &els, 1.);
    assert!(hit.contains(&"r".to_string()) && !hit.contains(&"l".to_string()));
    eraser.end_path();
    let mut erase_scene = Scene::new(els);
    let pending: FxHashSet<String> = hit.into_iter().collect();
    assert!(erase_elements(&mut erase_scene, &pending));
    assert!(erase_scene.get_element("r").unwrap().is_deleted && !erase_scene.get_element("l").unwrap().is_deleted);

    let mut img = shape(ElementType::Image, "im", 0., 0., 200., 100.);
    let upd = crop_element(&img, &vec![img.clone()], HandleType::Se, 400., 200., 100., 50., CropOpts::default());
    upd.apply(&mut img);
    assert!(img.width < 200. && img.image().unwrap().crop.is_some());
    let uncropped = get_uncropped_image_element(&img, &vec![img.clone()]);
    assert!(close(uncropped.width, 200., 1e-6) && uncropped.image().unwrap().crop.is_none());
    let placed = position_elements_on_grid(&[vec![rect("p1", 0., 0., 40., 40.)], vec![rect("p2", 0., 0., 40., 40.)]], 0., 0., 10.);
    assert_eq!(placed.len(), 2);
    assert_eq!(sniff_image_mime_type(&[137, 80, 78, 71, 13, 10, 26, 10]), Some(mime::PNG));
    assert_eq!(normalize_file_mime_type("a.excalidraw", "", b"{}"), mime::EXCALIDRAW);

    let payload = r#"{"type":"excalidraw","version":2,"elements":[]}"#;
    let encoded = encode_svg_base64_payload(payload);
    assert_eq!(decode_svg_base64_payload(&encoded).unwrap(), payload);
    let mut png = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
    let chunk = |ty: &[u8; 4], data: &[u8]| {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(ty);
        out.extend_from_slice(data);
        out.extend_from_slice(&0u32.to_be_bytes());
        out
    };
    png.extend(chunk(b"IHDR", &[0; 13]));
    png.extend(chunk(b"IEND", &[]));
    let with_meta = encode_png_metadata(&png, payload).unwrap();
    assert_eq!(decode_png_metadata(&with_meta).unwrap(), payload);

    let clip_el = rect("c1", 10., 20., 80., 40.);
    let copied = serialize_as_clipboard_json(&[&clip_el], None);
    let parsed = parse_clipboard(Some(&copied), None, false);
    let restored_clip = restore_pasted_elements(&parsed.elements.unwrap());
    assert_eq!(restored_clip.len(), 1);
    let mut paste_scene = Scene::default();
    let mut files = BTreeMap::new();
    let p_opts = PasteOpts { scene_point: [200., 200.], grid_size: None, retain_seed: false, preserve_frame_children_order: false, top_layer_frame: None, whole: false, measure: M, hooks: &NO_BINDING_HOOKS };
    assert!(add_elements_from_paste_or_library(&mut paste_scene, &mut files, &restored_clip, None, &AppState::default(), &p_opts).is_some());
    assert_eq!(paste_scene.non_deleted_elements().count(), 1);

    let skels = json!([{"type": "rectangle", "x": 0, "y": 0, "width": 120, "height": 60}]);
    let built = convert_to_excalidraw_elements(&skels, &TransformOpts { regenerate_ids: true, measure: M, hooks: &NO_BINDING_HOOKS }).unwrap();
    assert_eq!((built.len(), built[0].ty()), (1, ElementType::Rectangle));

    let snap_els = vec![rect("s1", 0., 0., 100., 50.), rect("s2", 200., 0., 100., 50.)];
    let ctx = SnapCtx { app: &AppState { objects_snap_mode_enabled: true, ..AppState::default() }, width: 1000., height: 1000., dragging_selection: true };
    let mut cache = SnapCache::default();
    cache.maybe_cache_reference_snap_points(&snap_els, &[&snap_els[0]], &ctx, &snap_els, None, true);
    let res = snap_dragged_elements(&[&snap_els[0]], [100., 2.], &ctx, None, &snap_els, &cache);
    assert!(res.snap_offset[1].abs() <= 2.);
}

#[test]
fn bucket_fill_shapes_occlusion_islands_gaps_and_complexity_safety() {
    let o = |x: f64, y: f64, w: f64, h: f64| ElementOpts { x, y, width: w, height: h, seed: Some(1), ..Default::default() };
    let area = |pts: &[Point]| {
        let mut a = 0.;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() { a += (pts[j][0] + pts[i][0]) * (pts[j][1] - pts[i][1]); j = i; }
        (a / 2.).abs()
    };

    for (el, pt, min_a, max_a) in [
        (new_element(ElementType::Rectangle, o(0., 0., 100., 100.)), [50., 50.], 9800., 10200.),
        (new_element(ElementType::Rectangle, ElementOpts { angle: PI / 5., ..o(0., 0., 100., 100.) }), [50., 50.], 9800., 10200.),
        (new_element(ElementType::Ellipse, o(0., 0., 100., 100.)), [50., 50.], 7000., 7900.),
        (new_element(ElementType::Diamond, o(0., 0., 200., 150.)), [100., 75.], 14500., 15500.),
    ] {
        let res = compute_bucket_fill_polygon(pt, std::slice::from_ref(&el), &vec![el.clone()], &BucketFillOptions::default()).unwrap();
        assert!(res.scene_points.len() > 3 && res.scene_points[0] == *res.scene_points.last().unwrap());
        let a = area(&res.scene_points);
        assert!(a >= min_a && a <= max_a, "area={a}");
    }

    let outer = new_element(ElementType::Rectangle, o(0., 0., 200., 200.));
    let island = new_element(ElementType::Rectangle, ElementOpts { background_color: "#a5d8ff".into(), fill_style: FillStyle::Solid, ..o(60., 60., 80., 80.) });
    let els = vec![outer.clone(), island.clone()];
    let ring = compute_bucket_fill_polygon([20., 20.], &els, &els, &BucketFillOptions::default()).unwrap();
    assert!(area(&ring.scene_points) < 36_000.);
    assert_eq!(compute_bucket_fill_polygon([100., 100.], &els, &els, &BucketFillOptions::default()).unwrap().owner_id.as_deref(), Some(island.id.as_str()));

    let walls = vec![
        line("t", 0., 0., vec![[0., 0.], [100., 0.]]),
        line("r", 100., 0., vec![[0., 0.], [0., 100.]]),
        line("b", 0., 100., vec![[0., 0.], [100., 0.]]),
        line("l", 0., 0., vec![[0., 0.], [0., 96.]]),
    ];
    let bridged = compute_bucket_fill_polygon([50., 50.], &walls, &walls, &BucketFillOptions::default()).unwrap();
    assert!(area(&bridged.scene_points) > 9000.);

    assert!(matches!(compute_bucket_fill_polygon([50., 50.], &[], &vec![], &BucketFillOptions::default()), Err(BucketFillFailureReason::NoOwner | BucketFillFailureReason::OpenRegion)));
    let open_wall = vec![line("w", 0., 0., vec![[0., 0.], [100., 0.]])];
    assert!(matches!(compute_bucket_fill_polygon([50., 50.], &open_wall, &open_wall, &BucketFillOptions::default()), Err(BucketFillFailureReason::NoOwner | BucketFillFailureReason::OpenRegion)));

    let mut dense = Vec::new();
    for i in 0..40 {
        dense.push(line(&format!("h{i}"), 0., i as f64 * 10., vec![[0., 0.], [400., 0.]]));
        dense.push(line(&format!("v{i}"), i as f64 * 10., 0., vec![[0., 0.], [0., 400.]]));
    }
    let t = std::time::Instant::now();
    let _ = compute_bucket_fill_polygon([205., 205.], &dense, &dense, &BucketFillOptions::default());
    assert!(t.elapsed().as_millis() < 2000);
}
