use super::common::{M, arrow, bind_text, close, ids, line, opts, rect, selected, setup, shape, text_el};
use fdl_core::board::actions::*;
use fdl_core::board::align::{Alignment, Axis, Position};
use fdl_core::board::app_state::{AppState, ArrowType};
use fdl_core::board::binding::*;
use fdl_core::board::bounds::*;
use fdl_core::board::consts::MIN_ZOOM;
use fdl_core::board::drag::*;
use fdl_core::board::duplicate::*;
use fdl_core::board::frame::*;
use fdl_core::board::handles::*;
use fdl_core::board::new_element::*;
use fdl_core::board::resize::*;
use fdl_core::board::scene::Scene;
use fdl_core::board::stats::*;
use fdl_core::board::types::*;
use fdl_core::board::viewport::*;
use fdl_core::board::zindex::*;
use std::collections::BTreeMap;

fn run_resize(s: &mut Scene, targets: &[&str], h: HandleType, mv: [f64; 2], shift: bool, alt: bool) {
    let orig: Vec<Element> = s.non_deleted_elements().cloned().collect();
    let sel_ids: Vec<String> = targets.iter().map(|t| t.to_string()).collect();
    let refs: Vec<&Element> = sel_ids.iter().map(|id| s.get_element(id).unwrap()).collect();
    let hc = if refs.len() == 1 {
        get_transform_handles(refs[0], 1., s, PointerType::Mouse, OmitSides::default()).get(h).unwrap()
    } else {
        let b = get_common_bounds(refs.iter().copied(), s);
        get_transform_handles_from_coords([b[0], b[1], b[2], b[3], (b[0] + b[2]) / 2., (b[1] + b[3]) / 2.], 0., 1., PointerType::Mouse, DEFAULT_OMIT_SIDES, 4., 4.).get(h).unwrap()
    };
    let (cx, cy) = (hc[0] + hc[2] / 2., hc[1] + hc[3] / 2.);
    let off = get_resize_offset_xy(Some(h), &refs, s, cx, cy);
    let o = TransformOpts { maintain_aspect_ratio: shift, resize_from_center: alt, ..Default::default() };
    transform_elements(&orig, h, &sel_ids, s, o, [cx + mv[0] - off[0], cy + mv[1] - off[1]], [0., 0.], M, &NO_BINDING_HOOKS);
}

#[test]
fn z_order_alignment_distribution_and_duplication_matrix() {
    setup();
    let els = vec![rect("a", 0., 0., 20., 20.), rect("b", 100., 50., 40., 30.), rect("c", 200., 120., 60., 40.)];
    fn order(v: &[Element]) -> Vec<&str> { v.iter().map(|e| e.id.as_str()).collect() }
    assert_eq!(order(&move_one_right(&els, &selected(&["a"]))), ["b", "a", "c"]);
    assert_eq!(order(&move_all_right(&els, &selected(&["a"]))), ["b", "c", "a"]);
    assert_eq!(order(&move_one_left(&els, &selected(&["c"]))), ["a", "c", "b"]);
    assert_eq!(order(&move_all_left(&els, &selected(&["c"]))), ["c", "a", "b"]);

    let all_sel = selected(&["a", "b", "c"]);
    assert!(align_actions_predicate(&els, &all_sel));
    assert!(!align_actions_predicate(&els, &selected(&["a"])));
    for (al, check) in [
        (Alignment { axis: Axis::X, position: Position::Start }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.x, 0., 1e-6))) as Box<dyn Fn(&[Element]) -> bool>),
        (Alignment { axis: Axis::X, position: Position::End }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.x + e.width, 260., 1e-6)))),
        (Alignment { axis: Axis::Y, position: Position::Start }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.y, 0., 1e-6)))),
        (Alignment { axis: Axis::Y, position: Position::End }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.y + e.height, 160., 1e-6)))),
        (Alignment { axis: Axis::X, position: Position::Center }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.x + e.width / 2., 130., 1e-6)))),
        (Alignment { axis: Axis::Y, position: Position::Center }, Box::new(|v: &[Element]| v.iter().all(|e| close(e.y + e.height / 2., 80., 1e-6)))),
    ] {
        let next = action_align(&els, &all_sel, al, &NO_BINDING_HOOKS).elements.unwrap();
        assert!(check(&next), "{al:?}");
    }
    let dh = action_distribute_horizontally(&els, &all_sel, &NO_BINDING_HOOKS).elements.unwrap();
    let gap1 = dh[1].x - (dh[0].x + dh[0].width);
    let gap2 = dh[2].x - (dh[1].x + dh[1].width);
    assert!(close(gap1, gap2, 1e-6));

    let mut g1 = rect("g1", 0., 0., 20., 20.);
    let mut g2 = rect("g2", 30., 0., 20., 20.);
    g1.group_ids = vec!["G".into()];
    g2.group_ids = vec!["G".into()];
    let g_els = vec![g1, g2, rect("solo", 200., 0., 20., 20.)];
    let g_app = AppState { selected_element_ids: ids(&["g1", "g2", "solo"]), selected_group_ids: BTreeMap::from([("G".into(), true)]), ..Default::default() };
    let aligned_g = action_align_right(&g_els, &g_app, &NO_BINDING_HOOKS).elements.unwrap();
    assert!(close(aligned_g[1].x - aligned_g[0].x, 30., 1e-6));

    let mut c = rect("c", 0., 0., 100., 60.);
    let mut l = text_el("l", "hi", 40., 20.);
    l.text_mut().unwrap().container_id = Some("c".into());
    bind_text(&mut c, &l);
    let dup_ids: rustc_hash::FxHashSet<String> = ["c".into()].into_iter().collect();
    let empty_g = BTreeMap::new();
    let dup = duplicate_elements(&[c, l], DuplicateMode::InPlace { ids: &dup_ids, editing_group_id: None, selected_group_ids: &empty_g }, false, None, &NO_BINDING_HOOKS);
    assert_eq!(dup.elements_with_duplicates.len(), 4);
    let nc = dup.elements_with_duplicates.iter().find(|e| e.id != "c" && e.ty() == ElementType::Rectangle).unwrap();
    let nl = dup.elements_with_duplicates.iter().find(|e| e.id != "l" && e.ty() == ElementType::Text).unwrap();
    assert_eq!(nl.container_id(), Some(nc.id.as_str()));
}

#[test]
fn single_and_multi_resize_flip_and_rotation_bound_arrows() {
    setup();
    let mut s = Scene::new(vec![rect("r", 0., 0., 100., 100.)]);
    run_resize(&mut s, &["r"], HandleType::Se, [50., 20.], false, false);
    assert!(close(s.get_element("r").unwrap().width, 150., 1e-3) && close(s.get_element("r").unwrap().height, 120., 1e-3));
    run_resize(&mut s, &["r"], HandleType::Se, [50., 10.], true, false);
    assert!(close(s.get_element("r").unwrap().width / s.get_element("r").unwrap().height, 150. / 120., 1e-2));
    run_resize(&mut s, &["r"], HandleType::Nw, [10., 10.], false, true);
    assert!(close(s.get_element("r").unwrap().x + s.get_element("r").unwrap().width / 2., 100., 1e-2));

    let mut img_s = Scene::new(vec![shape(ElementType::Image, "i", 0., 0., 100., 100.)]);
    run_resize(&mut img_s, &["i"], HandleType::Sw, [150., -150.], false, false);
    assert_eq!(img_s.get_element("i").unwrap().image().unwrap().scale, [-1., -1.]);

    let mut ms = Scene::new(vec![rect("r1", 0., 0., 100., 80.), shape(ElementType::Ellipse, "e1", 140., 40., 80., 60.)]);
    run_resize(&mut ms, &["r1", "e1"], HandleType::Se, [50., 30.], true, false);
    assert!(ms.get_element("r1").unwrap().width > 120. && ms.get_element("e1").unwrap().width > 95.);

    let mut fs = Scene::new(vec![shape(ElementType::Image, "im", 0., 0., 56., 77.), arrow("ar", 0., 0., vec![[0., 0.], [100., 50.]])]);
    let fl = action_flip_horizontal(fs.elements_including_deleted(), &selected(&["im", "ar"]), M, &NO_BINDING_HOOKS).elements.unwrap();
    fs = Scene::new(fl);
    assert_eq!(fs.get_element("im").unwrap().image().unwrap().scale, [-1., 1.]);
    assert!(close(fs.get_element("ar").unwrap().points().unwrap()[1][0], -100., 1e-3));

    let mut rs = Scene::new(vec![rect("r", 0., 0., 200., 100.), arrow("a", -80., 50., vec![[0., 0.], [85., 0.]])]);
    bind_binding_element("a", "r", BindMode::Orbit, StartOrEnd::End, &mut rs, 1., None, true, true);
    let orig: Vec<Element> = rs.non_deleted_elements().cloned().collect();
    let r = rs.get_element("r").unwrap().clone();
    let rh = get_transform_handles(&r, 1., &rs, PointerType::Mouse, OmitSides::default()).get(HandleType::Rotation).unwrap();
    let off = get_resize_offset_xy(Some(HandleType::Rotation), &[&r], &rs, rh[0] + rh[2] / 2., rh[1] + rh[3] / 2.);
    transform_elements(&orig, HandleType::Rotation, &["r".into()], &mut rs, TransformOpts { maintain_aspect_ratio: true, ..Default::default() }, [60. - off[0], 36. - off[1]], [0., 0.], M, &NO_BINDING_HOOKS);
    assert!(rs.get_element("r").unwrap().angle != 0. && rs.get_element("a").unwrap().linear().unwrap().end_binding.as_ref().unwrap().element_id == "r");
}

#[test]
fn frame_containment_drag_and_element_actions() {
    setup();
    let f = new_frame_element(opts("f", 0., 0., 200., 200.), None);
    let inside = rect("in", 20., 20., 40., 40.);
    let outside = rect("out", 300., 300., 40., 40.);
    let mut all = vec![f, inside, outside];
    let mut a = selected(&["in", "out"]);
    a.frame_to_highlight = Some("f".into());
    let fs = FrameState::new(&a, true);
    drop_selection_into_frame(&mut all, Some("f"), &fs);
    assert_eq!(all.iter().find(|e| e.id == "in").unwrap().frame_id.as_deref(), Some("f"));
    assert_eq!(all.iter().find(|e| e.id == "out").unwrap().frame_id, None);
    assert!(wrap_selection_removes_frame(&all, &selected(&["in"])));

    let mut s = Scene::new(all);
    let drag_state = DragState::new(&s);
    drag_selected_elements(&drag_state, &["in".into()], [300., 300.], &mut s, [0., 0.], None, &NO_BINDING_HOOKS);
    assert!(s.get_element("in").unwrap().x > 300.);

    let mut els = vec![rect("a", 0., 0., 50., 50.), rect("b", 80., 0., 50., 50.)];
    let grp = action_group(&els, &selected(&["a", "b"]));
    els = grp.elements.unwrap();
    let g_app = grp.app_state.unwrap();
    assert!(!els[0].group_ids.is_empty() && els[0].group_ids == els[1].group_ids);
    let ungrp = action_ungroup(&els, &g_app);
    els = ungrp.elements.unwrap();
    assert!(els.iter().all(|e| e.group_ids.is_empty()));

    let colored = action_change_stroke_color(&els, &selected(&["a"]), "#e03131").elements.unwrap();
    assert_eq!(colored[0].stroke_color, "#e03131");
    let del = action_delete_selected(&colored, &selected(&["a"]), true).elements.unwrap();
    assert!(del[0].is_deleted && !del[1].is_deleted);
}

#[test]
fn stats_inspector_and_keyboard_wheel_polygon_actions() {
    setup();
    for (v, step, want) in [(10., 10., 10.), (12., 15., 15.), (4.99, 10., 0.)] { assert_eq!(get_step_sized_value(v, step), want); }
    let mut s = Scene::new(vec![rect("r", 10., 20., 100., 50.)]);
    let a = selected(&["r"]);
    assert_eq!(single_value(s.get_element("r").unwrap(), StatsProperty::Width, &s, &a).and_then(|v| v.num()), Some(100.));
    let orig = field_elements(&[s.get_element("r").unwrap()], StatsProperty::Width, &s);
    let snap = snapshot(&s);
    apply_stats_change(&mut s, &StatsEdit { property: StatsProperty::Width, multi: false, originals: &orig, original_map: &snap, original_app: &a }, StatsChange::Typed(240.), &BindingCtx::from_app(&a), M);
    assert!(close(s.get_element("r").unwrap().width, 240., 1e-4));
    assert!(typed_value("not-a-number", Some(100.)).is_err());

    let c = Canvas { offset_left: 0., offset_top: 0., width: 1000., height: 800. };
    let vp = Viewport { scroll_x: 10., scroll_y: 20., zoom: 1. };
    assert_eq!(wheel_viewport(Wheel { dx: 30., dy: 40., ..Default::default() }, [500., 400.], vp, c).unwrap(), Viewport { scroll_x: -20., scroll_y: -20., zoom: 1. });
    assert!(wheel_viewport(Wheel { dy: -100., zoom_modifier: true, ..Default::default() }, [500., 400.], vp, c).unwrap().zoom > 1.);
    assert_eq!(wheel_viewport(Wheel { dy: 100., zoom_modifier: true, ..Default::default() }, [0., 0.], Viewport { zoom: get_normalized_zoom(MIN_ZOOM), ..vp }, c), None);
    assert_eq!(wheel_viewport(Wheel { dy: 40., panning: true, ..Default::default() }, [0., 0.], vp, c), None);
    assert_eq!(page_scroll(vp, c, false, false).scroll_y, 20. + 800.);
    assert_eq!([ArrowType::Sharp, ArrowType::Round, ArrowType::Elbow].map(ArrowType::next), [ArrowType::Round, ArrowType::Elbow, ArrowType::Sharp]);

    let mut open = line("open", 0., 0., vec![[0., 0.], [100., 0.], [100., 100.], [0., 100.]]);
    open.background_color = "#ffc9c9".into();
    let els = vec![open, rect("r", 0., 0., 10., 10.)];
    assert!(can_toggle_polygon(&els, &selected(&["open"])) && !can_toggle_polygon(&els, &selected(&["open", "r"])));
    let closed = action_toggle_polygon(&els, &selected(&["open"])).elements.unwrap();
    assert!(closed[0].is_line_polygon() && show_polygon_toggle(&closed, &selected(&["open"])));
    let reopened = action_toggle_polygon(&closed, &selected(&["open"])).elements.unwrap();
    assert!(!reopened[0].is_line_polygon() && reopened[0].background_color == "transparent");
    let mut r_leg = rect("a", 0., 0., 10., 10.);
    r_leg.roundness = Some(Roundness { kind: roundness::LEGACY, value: None });
    assert!(has_legacy_roundness(&[&r_leg]));

    let mut ns = Scene::new(vec![rect("rect", 200., 0., 100., 100.), arrow("arrow", 0., 50., vec![[0., 0.], [195., 0.]])]);
    bind_binding_element("arrow", "rect", BindMode::Orbit, StartOrEnd::End, &mut ns, 1., None, true, true);
    let before = ns.get_element("arrow").unwrap().linear().unwrap().end_binding.clone().unwrap();
    ns.mutate_element("arrow", true, |e| e.y += 20.);
    rebind_after_nudge(&["arrow".into(), "rect".into()], &mut ns, &BindingCtx::default());
    assert!(close(ns.get_element("arrow").unwrap().linear().unwrap().end_binding.as_ref().unwrap().fixed_point[1], before.fixed_point[1] + 0.2, 0.01));
}
