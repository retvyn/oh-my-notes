use super::common::{M, arrow, close, line, opts, rect, setup};
use fdl_core::board::binding::*;
use fdl_core::board::bounds::*;
use fdl_core::board::elbow::*;
use fdl_core::board::flowchart::*;
use fdl_core::board::linear::*;
use fdl_core::board::math::*;
use fdl_core::board::new_element::*;
use fdl_core::board::scene::Scene;
use fdl_core::board::types::*;
use fdl_core::board::utils::get_size_from_points;

fn draw_elbow(s: &mut Scene, id: &str, from: Point, to: Point) {
    let p = vec![[0., 0.], [to[0] - from[0], to[1] - from[1]]];
    let (w, h) = get_size_from_points(&p);
    s.insert_element(new_arrow_element(opts(id, from[0], from[1], w, h), p, None, Some(Arrowhead::Arrow), true, None));
    let o = BindOpts { new_arrow: true, ..Default::default() };
    bind_or_unbind_binding_element(id, &PointsPositionUpdates::from([(0, PointUpdate::at([0., 0.]))]), from, s, &BindingCtx::default(), &o);
    let a = s.get_element(id).unwrap().clone();
    mutate_elbow_arrow(s, id, &ElbowUpdate { points: Some(vec![[0., 0.], [to[0] - a.x, to[1] - a.y]]), ..Default::default() }, &ElbowOptions { is_dragging: true, ..Default::default() }, &NO_BINDING_HOOKS);
    let pts = s.get_element(id).unwrap().points().unwrap().to_vec();
    bind_or_unbind_binding_element(id, &PointsPositionUpdates::from([(pts.len() - 1, PointUpdate::at(*pts.last().unwrap()))]), to, s, &BindingCtx::default(), &o);
}

#[test]
fn arrow_binding_orbit_inside_rotation_unbind_and_legacy_repair() {
    setup();
    let r1 = rect("r1", 0., 0., 100., 100.);
    let r2 = new_element(ElementType::Ellipse, opts("r2", 300., 0., 100., 100.));
    let a = arrow("a", 105., 50., vec![[0., 0.], [190., 0.]]);
    let mut s = Scene::new(vec![r1, r2, a]);
    bind_binding_element("a", "r1", BindMode::Orbit, StartOrEnd::Start, &mut s, 1., None, true, true);
    bind_binding_element("a", "r2", BindMode::Inside, StartOrEnd::End, &mut s, 1., None, true, true);
    let al = s.get_element("a").unwrap().linear().unwrap();
    assert_eq!(al.start_binding.as_ref().map(|b| (b.element_id.as_str(), b.mode)), Some(("r1", BindMode::Orbit)));
    assert_eq!(al.end_binding.as_ref().map(|b| (b.element_id.as_str(), b.mode)), Some(("r2", BindMode::Inside)));
    assert!(s.get_element("r1").unwrap().bound_elements.iter().flatten().any(|b| b.id == "a"));

    let before_x = s.get_element("a").unwrap().x;
    s.mutate_element("r1", true, |e| e.x += 50.);
    update_bound_elements("r1", &mut s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
    assert!(s.get_element("a").unwrap().x > before_x);

    unbind_binding_element("a", StartOrEnd::Start, &mut s);
    assert!(s.get_element("a").unwrap().linear().unwrap().start_binding.is_none());
    assert!(s.get_element("r1").unwrap().bound_elements.iter().flatten().all(|b| b.id != "a"));

    let legacy_target = rect("lt", 200., 0., 100., 100.);
    let legacy_arrow = arrow("la", 0., 50., vec![[0., 0.], [250., 0.]]);
    let map = vec![legacy_target.clone(), legacy_arrow.clone()];
    let repaired = repair_legacy_binding(&legacy_arrow, StartOrEnd::End, &legacy_target, &map).unwrap();
    assert_eq!((repaired.element_id.as_str(), repaired.mode), ("lt", BindMode::Inside));
}

#[test]
fn elbow_arrow_routing_fixed_segments_and_orthogonality() {
    setup();
    let mut s = Scene::new(vec![rect("r1", -100., -50., 100., 100.), rect("r2", 200., 150., 100., 100.)]);
    draw_elbow(&mut s, "a", [0., 0.], [200., 200.]);
    assert!(validate_elbow_points(s.get_element("a").unwrap().points().unwrap(), 1.));

    let ed = LinearElementEditor::new("a", &mut s, false).unwrap();
    let none = Modifiers { shift: false, alt: false, ctrl_or_cmd: false };
    let r = ed.handle_pointer_down(&mut s, &LinearCtx::default(), [100., 100.], &none, false);
    let mut ed = r.linear_element_editor.unwrap_or(ed);
    if let DragOutcome::Segment(next) | DragOutcome::Dragged(next, _) = ed.handle_drag(&mut s, &LinearCtx::default(), [120., 100.], &none) { ed = next; }
    let _ = finalize_linear_gesture(&ed, &mut s, &LinearCtx::default(), &FinalizePointer { scene_coords: [120., 100.], mods: none, hit_bound_text: false }, false);
    assert_eq!(s.get_element("a").unwrap().elbow().unwrap().fixed_segments.as_ref().map(|f| f.len()), Some(1));
    assert!(validate_elbow_points(s.get_element("a").unwrap().points().unwrap(), 1.));

    let seg_idx = s.get_element("a").unwrap().elbow().unwrap().fixed_segments.as_ref().unwrap()[0].index;
    delete_fixed_segment(&mut s, "a", seg_idx, &NO_BINDING_HOOKS);
    assert!(s.get_element("a").unwrap().elbow().unwrap().fixed_segments.as_ref().is_none_or(Vec::is_empty));

    s.mutate_element("r2", true, |e| { e.x += 80.; e.y -= 40.; });
    update_bound_elements("r2", &mut s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
    assert!(validate_elbow_points(s.get_element("a").unwrap().points().unwrap(), 1.));
}

#[test]
fn linear_editor_midpoints_dragging_point_deletion_and_finalization() {
    setup();
    let l = new_linear_element(ElementOpts { id: Some("l".into()), x: 0., y: 0., width: 100., height: 0., roughness: 0., roundness: Some(Roundness { kind: roundness::PROPORTIONAL_RADIUS, value: None }), ..Default::default() }, vec![[0., 0.], [100., 0.]], None);
    let mut s = Scene::new(vec![l]);
    assert!(can_toggle_linear_editor(&[s.get_element("l").unwrap()], None));
    let ed = LinearElementEditor::new("l", &mut s, true).unwrap();
    let mids = get_editor_mid_points(s.get_element("l").unwrap(), &s, 1., true);
    let mid = mids[0].unwrap();
    assert!(close(mid[0], 50., 1e-6) && close(mid[1], 0., 1e-6));

    let none = Modifiers { shift: false, alt: false, ctrl_or_cmd: false };
    let r = ed.handle_pointer_down(&mut s, &LinearCtx::default(), mid, &none, false);
    let ed = r.linear_element_editor.unwrap_or(ed);
    let ed = match ed.handle_drag(&mut s, &LinearCtx::default(), [50., 40.], &none) {
        DragOutcome::MidpointAdded(e) | DragOutcome::Dragged(e, _) => e,
        _ => ed,
    };
    let ed = ed.handle_pointer_up(false, 1., &mut s, &NO_BINDING_HOOKS);
    assert_eq!(s.get_element("l").unwrap().points().unwrap().len(), 3);
    let (_, done) = finalize_element("l", Some(&ed), &FinalizeElement::default(), &mut s, &LinearCtx::default());
    assert!(done.is_some());

    let mut pl = line("p", 0., 0., vec![[0., 0.], [100., 0.], [100., 100.], [0., 100.]]);
    pl.roughness = 0.;
    let mut ps = Scene::new(vec![pl]);
    let mut ped = LinearElementEditor::new("p", &mut ps, true).unwrap();
    ped.selected_points_indices = Some(vec![1]);
    delete_points(&mut ps, "p", &[1], Some(&ped), &NO_BINDING_HOOKS);
    assert_eq!(ps.get_element("p").unwrap().points().unwrap().len(), 3);
}

#[test]
fn arrow_label_sliding_and_flowchart_layout_navigation() {
    setup();
    let mut a = arrow("a", 0., 0., vec![[0., 0.], [200., 0.]]);
    let label = new_text_element(TextOpts { text: "go".into(), container_id: Some("a".into()), ..Default::default() }, ElementOpts { id: Some("lbl".into()), ..ElementOpts::at(90., -10.) }, M);
    a.bound_elements = Some(vec![BoundElement { id: "lbl".into(), kind: BoundType::Text }]);
    let mut s = Scene::new(vec![a, label]);
    let ed = LinearElementEditor::new("a", &mut s, false).unwrap();
    assert!(ed.handle_bound_text_dragging(&mut s, [160., 0.]).is_some());
    let t = s.get_element("lbl").unwrap().text().unwrap().label_position.flatten().unwrap();
    assert!(t > 0.7 && t <= 1.);
    let pos = get_bound_text_element_position(s.get_element("a").unwrap(), s.get_element("lbl").unwrap(), &s);
    assert!(pos[0] > 120.);

    let root = rect("root", 0., 0., 100., 60.);
    let mut fs = Scene::new(vec![root.clone()]);
    let (created, _) = add_new_nodes("root", Some(Arrowhead::Arrow), 1., LinkDirection::Right, &mut fs, 1, None, &NO_BINDING_HOOKS);
    let node_id = created.iter().find(|e| e.ty() == ElementType::Rectangle).unwrap().id.clone();
    assert!(created.iter().any(|e| e.is_arrow()));
    let mut all = fs.elements_including_deleted().to_vec();
    all.extend(created);
    let fs = Scene::new(all);
    assert!(fs.get_element(&node_id).unwrap().x > root.x + root.width);
    let mut nav = FlowChartNavigator::default();
    assert_eq!(nav.explore_by_direction(fs.get_element("root").unwrap(), &fs, LinkDirection::Right).as_deref(), Some(node_id.as_str()));
    assert_eq!(nav.explore_by_direction(fs.get_element(&node_id).unwrap(), &fs, LinkDirection::Left).as_deref(), Some("root"));
}
