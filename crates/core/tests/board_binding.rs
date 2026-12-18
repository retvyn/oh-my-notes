mod board {
    use fdl_core::board::arrow_text::*;
    use fdl_core::board::binding::*;
    use fdl_core::board::bounds::get_point_at_index_global_coordinates;
    use fdl_core::board::deconstruct::get_all_midpoints;
    use fdl_core::board::history::{ElementMap, HistoryHooks, NoHooks};
    use fdl_core::board::math::*;
    use fdl_core::board::mutate::fix_timestamp;
    use fdl_core::board::new_element::*;
    use fdl_core::board::random::reseed;
    use fdl_core::board::restore::{RestoreOpts, restore_elements};
    use fdl_core::board::scene::Scene;
    use fdl_core::board::types::*;
    use fdl_core::board::utils::{ElementsMap, get_size_from_points};
    use rustc_hash::{FxHashMap, FxHashSet};
    use serde_json::json;

    fn setup() { reseed(7); fix_timestamp(Some(1)); }
    fn close(a: f64, e: f64, digits: i32) { assert!((a - e).abs() < 10f64.powi(-digits) / 2., "{a} not close to {e} ({digits} digits)"); }
    fn opts(id: &str, x: f64, y: f64, w: f64, h: f64) -> ElementOpts { ElementOpts { id: Some(id.into()), x, y, width: w, height: h, ..Default::default() } }
    fn shape(ty: ElementType, id: &str, x: f64, y: f64, w: f64, h: f64) -> Element { new_element(ty, opts(id, x, y, w, h)) }
    fn rect(id: &str, x: f64, y: f64, w: f64, h: f64) -> Element { shape(ElementType::Rectangle, id, x, y, w, h) }
    fn arrow(id: &str, x: f64, y: f64, points: Vec<Point>) -> Element {
        let (w, h) = get_size_from_points(&points);
        new_arrow_element(opts(id, x, y, w, h), points, None, Some(Arrowhead::Arrow), false, None)
    }
    fn elbow(id: &str, x: f64, y: f64, points: Vec<Point>) -> Element {
        let (w, h) = get_size_from_points(&points);
        new_arrow_element(opts(id, x, y, w, h), points, None, Some(Arrowhead::Arrow), true, None)
    }
    fn drag(i: usize, p: Point) -> PointsPositionUpdates { PointsPositionUpdates::from([(i, PointUpdate::at(p))]) }
    fn get<'a>(s: &'a Scene, id: &str) -> &'a Element { s.get_element(id).unwrap() }
    fn start(s: &Scene, id: &str) -> Option<FixedPointBinding> { get(s, id).linear().unwrap().start_binding.clone() }
    fn end(s: &Scene, id: &str) -> Option<FixedPointBinding> { get(s, id).linear().unwrap().end_binding.clone() }
    fn end_point(s: &Scene, id: &str) -> Point { get_point_at_index_global_coordinates(get(s, id), -1, s) }
    fn in_unit(b: &FixedPointBinding) -> bool { b.fixed_point.iter().all(|v| (0. ..=1.).contains(v)) }
    fn move_by(s: &mut Scene, id: &str, dx: f64, dy: f64) {
        s.mutate_element(id, true, |e| { e.x += dx; e.y += dy; });
        update_bound_elements(id, s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
    }

    fn draw(s: &mut Scene, id: &str, from: Point, to: Point, ctx: &BindingCtx, angle_locked: bool, end_local: Option<Point>) {
        let to_local = end_local.unwrap_or([to[0] - from[0], to[1] - from[1]]);
        s.insert_element(arrow(id, from[0], from[1], vec![[0., 0.], to_local]));
        let o = BindOpts { new_arrow: true, angle_locked, ..Default::default() };
        bind_or_unbind_binding_element(id, &drag(0, [0., 0.]), from, s, ctx, &o);
        let st = LinearDragState { origin: Some(from), arrow_start_is_inside: start(s, id).is_some_and(|b| b.mode == BindMode::Inside), ..Default::default() };
        let p = *get(s, id).points().unwrap().last().unwrap();
        bind_or_unbind_binding_element(id, &drag(1, p), to, s, &BindingCtx { drag: Some(&st), ..*ctx }, &o);
    }
    fn ctx() -> BindingCtx<'static> { BindingCtx::default() }

    #[test]
    fn both_endpoints_inside_the_same_element_bind_inside() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 100., 100., 100., 100.)]);
        draw(&mut s, "arrow", [110., 110.], [160., 160.], &ctx(), false, None);
        let a = get(&s, "arrow");
        assert_eq!((a.x, a.y), (110., 110.));
        let (sb, eb) = (start(&s, "arrow").unwrap(), end(&s, "arrow").unwrap());
        assert_eq!((sb.element_id.as_str(), eb.element_id.as_str()), ("rect", "rect"));
        assert!(in_unit(&sb) && in_unit(&eb));
        assert_eq!((sb.mode, eb.mode), (BindMode::Inside, BindMode::Inside));
        move_by(&mut s, "rect", 180., -40.);
        let a = get(&s, "arrow");
        assert_eq!((a.x, a.y), (290., 70.));
        let p = [10., 10.];
        bind_or_unbind_binding_element("arrow", &drag(0, p), [300., 80.], &mut s, &ctx(), &BindOpts::default());
        let before = (get(&s, "arrow").x, get(&s, "arrow").y);
        assert_eq!(start(&s, "arrow").unwrap().mode, BindMode::Inside);
        move_by(&mut s, "rect", 150., 0.);
        let a = get(&s, "arrow");
        close(a.x, before.0 + 150., 6);
        close(a.y, before.1, 6);
    }

    #[test]
    fn multi_point_arrow_keeps_its_inner_points_when_one_end_moves() {
        setup();
        let mut a = arrow("arrow", 100., 50., vec![[0., 0.], [50., -20.], [150., 20.], [200., 0.]]);
        let l = a.linear_mut().unwrap();
        l.start_binding = Some(FixedPointBinding { element_id: "left".into(), fixed_point: [0.5, 0.5], mode: BindMode::Orbit });
        l.end_binding = Some(FixedPointBinding { element_id: "right".into(), fixed_point: [0.5, 0.5], mode: BindMode::Orbit });
        let mut left = rect("left", 0., 0., 100., 100.);
        let mut right = rect("right", 300., 0., 100., 100.);
        for r in [&mut left, &mut right] { r.bound_elements = Some(vec![BoundElement { id: "arrow".into(), kind: BoundType::Arrow }]); }
        let mut s = Scene::new(vec![left, right, a]);
        let inner = |s: &Scene| { let a = get(s, "arrow"); let p = a.points().unwrap(); [[a.x + p[1][0], a.y + p[1][1]], [a.x + p[2][0], a.y + p[2][1]]] };
        let before = inner(&s);
        move_by(&mut s, "right", 0., 50.);
        let after = inner(&s);
        for (b, a) in before.iter().zip(&after) { close(a[0], b[0], 9); close(a[1], b[1], 9); }
    }

    fn frame_scene() -> Scene {
        let frame = new_frame_element(opts("frame", 200., 200., 400., 400.), None);
        let mut child = rect("child", 300., 300., 100., 100.);
        child.frame_id = Some("frame".into());
        Scene::new(vec![frame, child])
    }

    #[test]
    fn binding_to_frames() {
        setup();
        let mut s = frame_scene();
        draw(&mut s, "a", [50., 50.], [500., 500.], &ctx(), false, None);
        assert_eq!(end(&s, "a"), None);
        let mut s = frame_scene();
        draw(&mut s, "a", [50., 50.], [350., 350.], &ctx(), false, None);
        assert_eq!(end(&s, "a").unwrap().element_id, "child");
        let mut s = frame_scene();
        draw(&mut s, "a", [50., 50.], [500., 610.], &ctx(), false, None);
        let b = end(&s, "a").unwrap();
        assert_eq!((b.element_id.as_str(), b.mode), ("frame", BindMode::Orbit));
    }

    #[test]
    fn binds_an_arrow_dropped_at_a_circles_exact_center() {
        setup();
        let mut s = Scene::new(vec![shape(ElementType::Ellipse, "circle", 100., -100., 200., 200.)]);
        draw(&mut s, "a", [-100., 0.], [200., 0.], &ctx(), false, None);
        assert_eq!(end(&s, "a").unwrap().element_id, "circle");
    }

    #[test]
    fn simple_arrow_ends_a_binding_gap_outside_a_diamonds_left_vertex() {
        for rounded in [false, true] {
            setup();
            let mut d = shape(ElementType::Diamond, "diamond", 100., -100., 200., 200.);
            if rounded { d.roundness = Some(Roundness { kind: roundness::PROPORTIONAL_RADIUS, value: None }); }
            let [_, _, left, _] = get_all_midpoints(&d, &vec![d.clone()]);
            let gap = get_binding_gap(d.stroke_width);
            let mut s = Scene::new(vec![d]);
            draw(&mut s, "a", [-200., left[1]], [left[0] - 4., left[1] + 2.], &ctx(), false, None);
            assert_eq!(end(&s, "a").unwrap().element_id, "diamond");
            let [x, y] = end_point(&s, "a");
            close(x, left[0] - gap, 0);
            close(y, left[1], 0);
        }
    }

    #[test]
    fn new_arrow_start_point_binding() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 100., 100., 100., 100.)]);
        draw(&mut s, "a", [205., 150.], [250., 150.], &ctx(), false, None);
        let b = start(&s, "a").unwrap();
        assert_eq!((b.element_id.as_str(), b.mode), ("rect", BindMode::Orbit));
        assert_eq!(end(&s, "a"), None);
    }

    #[test]
    fn new_arrow_end_point_binding() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 100., 100., 100., 100.)]);
        draw(&mut s, "a", [50., 150.], [95., 95.], &ctx(), false, None);
        let b = end(&s, "a").unwrap();
        assert_eq!((b.element_id.as_str(), b.mode), ("rect", BindMode::Orbit));
        assert_eq!(start(&s, "a"), None);
    }

    #[test]
    fn unbinds_on_bound_element_deletion() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 60., 0., 100., 100.)]);
        draw(&mut s, "a", [0., 5.], [70., 75.], &ctx(), false, None);
        assert_eq!(end(&s, "a").unwrap().element_id, "rect");
        s.mutate_element("rect", true, |e| e.is_deleted = true);
        let deleted = vec![get(&s, "rect").clone()];
        fix_bindings_after_deletion(&mut s, &deleted);
        assert_eq!(end(&s, "a"), None);
    }

    #[test]
    fn duplicating_bound_elements_together_keeps_the_bindings() {
        setup();
        let mut s = Scene::new(vec![rect("left", 0., 0., 200., 500.), rect("right", 400., 200., 200., 500.)]);
        draw(&mut s, "arrow", [190., 250.], [407., 251.], &ctx(), false, None);
        assert_eq!(start(&s, "arrow").unwrap().element_id, "left");
        assert_eq!(end(&s, "arrow").unwrap().element_id, "right");
        let ids = ["left", "right", "arrow"];
        let map: FxHashMap<String, String> = ids.iter().map(|id| (id.to_string(), format!("{id}-copy"))).collect();
        let mut dups: Vec<Element> = ids.iter().map(|id| { let mut e = get(&s, id).clone(); e.id = map[*id].clone(); e }).collect();
        let lookup = dups.clone();
        fix_duplicated_bindings_after_duplication(&mut dups, &map, &lookup, &NO_BINDING_HOOKS);
        for e in &dups {
            if let Some(l) = e.linear() {
                assert_eq!(l.start_binding.as_ref().unwrap().element_id, "left-copy");
                assert_eq!(l.end_binding.as_ref().unwrap().element_id, "right-copy");
            } else {
                assert_eq!(e.bound_elements.as_ref().unwrap()[0].id, "arrow-copy");
            }
        }
        let map: FxHashMap<String, String> = [("arrow".to_string(), "a2".to_string())].into_iter().collect();
        let mut dups = vec![get(&s, "arrow").clone()];
        fix_duplicated_bindings_after_duplication(&mut dups, &map, &s, &NO_BINDING_HOOKS);
        assert_eq!((&dups[0].linear().unwrap().start_binding, &dups[0].linear().unwrap().end_binding), (&None, &None));
    }

    #[test]
    fn point_like_element_binds_to_its_center_and_the_arrow_stays_put_when_it_grows() {
        for elbowed in [false, true] {
            setup();
            let r = rect("rect", 200., 50., 0.00005, 0.00005);
            let a = if elbowed { elbow("arrow", 0., 50., vec![[0., 0.], [195., 0.]]) } else { arrow("arrow", 0., 50., vec![[0., 0.], [195., 0.]]) };
            let mut s = Scene::new(vec![r, a]);
            bind_binding_element("arrow", "rect", BindMode::Orbit, StartOrEnd::End, &mut s, 1., None, true, true);
            let b = end(&s, "arrow").unwrap();
            assert_eq!(b.element_id, "rect");
            close(b.fixed_point[0], 0.5001, 2);
            close(b.fixed_point[1], 0.5001, 2);
            s.mutate_element("rect", true, |e| { e.width = 300.; e.height = 200.; });
            update_bound_elements("rect", &mut s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
            let a = get(&s, "arrow");
            assert!(a.width.abs() < 1000. && a.height.abs() < 1000., "{} x {}", a.width, a.height);
        }
    }

    #[test]
    fn arrow_drawing_with_binding_disabled() {
        setup();
        let mut s = Scene::new(vec![rect("baselineRect", 100., 100., 400., 200.)]);
        draw(&mut s, "a", [200., 200.], [700., 200.], &ctx(), false, None);
        assert_eq!(start(&s, "a").unwrap().element_id, "baselineRect");
        let off = BindingCtx { is_binding_enabled: false, ..ctx() };
        let mut s = Scene::new(vec![rect("rect1", 100., 100., 400., 200.)]);
        draw(&mut s, "a", [200., 200.], [700., 200.], &off, false, None);
        assert_eq!(start(&s, "a"), None);
        let mut s = Scene::new(vec![rect("rect2", 500., 100., 300., 200.)]);
        draw(&mut s, "a", [100., 200.], [600., 200.], &off, false, None);
        assert_eq!(end(&s, "a"), None);
    }

    #[test]
    fn does_not_snap_to_midpoint_when_midpoint_snapping_is_off() {
        setup();
        let r = rect("rectNoMidSnap", 100., 100., 400., 200.);
        let a = arrow("a", 0., 250., vec![[0., 0.], [502., -48.]]);
        let map = vec![r.clone(), a.clone()];
        let p = [502., 202.];
        assert_eq!(project_fixed_point_onto_diagonal(&a, p, &r, StartOrEnd::End, &map, 1., true), Some([500., 200.]));
        assert_ne!(project_fixed_point_onto_diagonal(&a, p, &r, StartOrEnd::End, &map, 1., false), Some([500., 200.]));
    }

    #[test]
    fn angle_locked_binding_does_not_snap_to_the_grid_when_grid_mode_is_off() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 600., 300., 200., 200.)]);
        let c = BindingCtx { grid_mode_enabled: false, grid_size: 20., ..ctx() };
        draw(&mut s, "a", [300., 333.], [596., 347.], &c, true, Some([296., 0.]));
        assert_eq!(end(&s, "a").unwrap().element_id, "rect");
        let a = get(&s, "a");
        close(a.y + a.points().unwrap().last().unwrap()[1], a.y + a.points().unwrap()[0][1], 2);
    }

    #[test]
    fn grid_axis_follows_the_incoming_direction_on_rotated_bindables() {
        setup();
        let mut e = shape(ElementType::Ellipse, "ellipse", 610., 300., 240., 120.);
        e.angle = PI / 3.;
        let mut s = Scene::new(vec![e]);
        let c = BindingCtx { grid_mode_enabled: true, grid_size: 20., ..ctx() };
        draw(&mut s, "a", [400., 360.], [658., 360.], &c, false, Some([260., 0.]));
        assert_eq!(end(&s, "a").unwrap().element_id, "ellipse");
        let a = get(&s, "a");
        close(a.y + a.points().unwrap().last().unwrap()[1], a.y + a.points().unwrap()[0][1], 1);
    }

    fn ep_arrow(id: &str, from: Point, to: Point, sw: f64) -> Element {
        let mut a = arrow(id, from[0], from[1], vec![[0., 0.], [to[0] - from[0], to[1] - from[1]]]);
        a.stroke_width = sw;
        a
    }

    #[test]
    fn finds_free_arrow_endpoints() {
        setup();
        let els = vec![ep_arrow("arrow", [100., 300.], [100., 100.], 2.)];
        assert_eq!(get_unbound_arrow_endpoint_at_point([100., 100.], &els, &els, 1.), Some(ArrowEndpoint { arrow: "arrow".into(), start_or_end: StartOrEnd::End }));
        assert_eq!(get_unbound_arrow_endpoint_at_point([400., 400.], &els, &els, 1.), None);
        let mut a = ep_arrow("arrow", [100., 300.], [100., 100.], 2.);
        a.linear_mut().unwrap().end_binding = Some(FixedPointBinding { element_id: "other".into(), fixed_point: [0.5001, 0.5001], mode: BindMode::Orbit });
        let els = vec![a, rect("other", 400., 400., 100., 100.)];
        assert_eq!(get_unbound_arrow_endpoint_at_point([100., 100.], &els, &els, 1.), None);
        assert_eq!(get_unbound_arrow_endpoint_at_point([100., 300.], &els, &els, 1.).unwrap().start_or_end, StartOrEnd::Start);
    }

    #[test]
    fn placement_strategy() {
        setup();
        let cases = [
            ([100., 300.], [100., 100.], [0.5001, 1.], TextAlign::Center, VerticalAlign::Bottom),
            ([100., 100.], [300., 100.], [0., 0.5001], TextAlign::Left, VerticalAlign::Middle),
            ([100., 100.], [100., 300.], [0.5001, 0.], TextAlign::Center, VerticalAlign::Top),
            ([300., 100.], [100., 100.], [1., 0.5001], TextAlign::Right, VerticalAlign::Middle),
        ];
        for (from, to, fp, ta, va) in cases {
            let a = ep_arrow("arrow", from, to, 2.);
            let b = get_text_binding_for_arrow_endpoint(&a, StartOrEnd::End, &vec![a.clone()], 2.).unwrap();
            assert_eq!((b.fixed_point, b.text_align, b.vertical_align), (fp, ta, va));
        }
        let a = ep_arrow("arrow", [100., 100.], [300., 100.], 2.);
        let b = get_text_binding_for_arrow_endpoint(&a, StartOrEnd::Start, &vec![a.clone()], 2.).unwrap();
        assert_eq!((b.fixed_point, b.text_align), ([1., 0.5001], TextAlign::Right));
    }

    fn bind_text(a: &Element, b: &EndpointTextBinding, w: f64, h: f64, sw: f64) -> Scene {
        let (rx, ry) = get_text_anchor_ratios(b.text_align, b.vertical_align);
        let mut t = rect("text", b.anchor[0] - w * rx, b.anchor[1] - h * ry, w, h);
        t.kind = Kind::Text(TextData { font_size: 20., font_family: 5, base_font_size: None, text: "x".into(), text_align: b.text_align, vertical_align: b.vertical_align,
            container_id: None, original_text: "x".into(), auto_resize: true, line_height: 1.25, label_position: None });
        t.stroke_width = sw;
        let mut s = Scene::new(vec![a.clone(), t]);
        bind_binding_element_to_fixed_point(&a.id, "text", StartOrEnd::End, b.fixed_point, &mut s);
        s
    }
    fn grow(s: &mut Scene, w: f64, h: f64) {
        let t = get(s, "text").clone();
        let (rx, ry) = { let d = t.text().unwrap(); get_text_anchor_ratios(d.text_align, d.vertical_align) };
        let (ax, ay) = (t.x + t.width * rx, t.y + t.height * ry);
        s.mutate_element("text", true, |e| { e.width = w; e.height = h; e.x = ax - w * rx; e.y = ay - h * ry; });
        update_bound_elements("text", s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
    }
    fn assert_tip(s: &Scene, tip: Point) { let p = end_point(s, "arrow"); close(p[0], tip[0], 1); close(p[1], tip[1], 1); }

    #[test]
    fn the_arrow_stays_put() {
        setup();
        let a = ep_arrow("arrow", [100., 300.], [100., 100.], 2.);
        let tip = [100., 100.];
        let b = get_text_binding_for_arrow_endpoint(&a, StartOrEnd::End, &vec![a.clone()], 2.).unwrap();
        let mut s = bind_text(&a, &b, 60., 25., 2.);
        assert_eq!(get(&s, "text").bound_elements.as_ref().unwrap()[0].id, "arrow");
        assert!(is_endpoint_bound_text(get(&s, "text"), &s));
        grow(&mut s, 70., 25.);
        assert_tip(&s, tip);
        grow(&mut s, 190., 50.);
        assert_tip(&s, tip);
        for from in [[100., 100.], [160., 100.], [100., 160.]] {
            let a = ep_arrow("arrow", from, [300., 300.], 2.);
            let b = get_text_binding_for_arrow_endpoint(&a, StartOrEnd::End, &vec![a.clone()], 2.).unwrap();
            let mut s = bind_text(&a, &b, 12., 25., 2.);
            grow(&mut s, 14., 25.);
            assert_tip(&s, [300., 300.]);
            grow(&mut s, 250., 25.);
            assert_tip(&s, [300., 300.]);
        }
        for (arrow_sw, text_sw) in [(2., 4.), (4., 1.), (1., 2.)] {
            let a = ep_arrow("arrow", [100., 300.], [100., 100.], arrow_sw);
            let b = get_text_binding_for_arrow_endpoint(&a, StartOrEnd::End, &vec![a.clone()], text_sw).unwrap();
            let mut s = bind_text(&a, &b, 12., 25., text_sw);
            grow(&mut s, 14., 25.);
            assert_tip(&s, tip);
            grow(&mut s, 250., 25.);
            assert_tip(&s, tip);
        }
    }

    #[test]
    fn reroutes_other_arrows_bound_to_a_moved_text() {
        setup();
        let mut t = rect("text", 200., 280., 300., 50.);
        t.kind = Kind::Text(TextData { font_size: 20., font_family: 5, base_font_size: None, text: "x".into(), text_align: TextAlign::Right,
            vertical_align: VerticalAlign::Middle, container_id: None, original_text: "x".into(), auto_resize: false, line_height: 1.25, label_position: None });
        t.bound_elements = Some(vec![BoundElement { id: "fromTop".into(), kind: BoundType::Arrow }]);
        let mut a = ep_arrow("fromTop", [350., 120.], [350., 260.], 2.);
        a.linear_mut().unwrap().end_binding = Some(FixedPointBinding { element_id: "text".into(), fixed_point: [0.5001, 0.], mode: BindMode::Orbit });
        let mut s = Scene::new(vec![t, a]);
        let tip_before = end_point(&s, "fromTop");
        s.mutate_element("text", true, |e| { e.x = 100.; e.y = 292.5; e.width = 400.; e.height = 25.; });
        update_bound_elements("text", &mut s, &UpdateBoundOpts::default(), &NO_BINDING_HOOKS);
        let text = get(&s, "text").clone();
        let tip = end_point(&s, "fromTop");
        assert_ne!(tip, tip_before);
        assert!(tip[1] < text.y);
        let centre = text.x + text.width / 2.;
        assert!((tip[0] - centre).abs() < (tip_before[0] - centre).abs());
        let (_, anchor_x) = get_endpoint_bound_text_drag_anchor(&text);
        assert_eq!(anchor_x, 500.);
    }

    #[test]
    fn unbinding_keeps_the_listing_while_the_other_end_is_bound_there() {
        setup();
        let mut s = Scene::new(vec![rect("rect", 100., 100., 100., 100.)]);
        draw(&mut s, "a", [110., 110.], [160., 160.], &ctx(), false, None);
        assert_eq!(get(&s, "rect").bound_elements.as_ref().unwrap().len(), 1);
        assert_eq!(unbind_binding_element("a", StartOrEnd::Start, &mut s), Some("rect".into()));
        assert_eq!(get(&s, "rect").bound_elements.as_ref().unwrap().len(), 1);
        unbind_binding_element("a", StartOrEnd::End, &mut s);
        assert!(get(&s, "rect").bound_elements.as_ref().unwrap().is_empty());
    }

    #[test]
    fn history_hooks_update_bound_arrows() {
        setup();
        let mut s = Scene::new(vec![rect("left", 0., 0., 100., 100.), rect("right", 300., 0., 100., 100.)]);
        draw(&mut s, "a", [105., 50.], [295., 50.], &ctx(), false, None);
        let mut m: ElementMap = s.elements_including_deleted().iter().cloned().collect();
        let before = get_point_at_index_global_coordinates(m.get("a").unwrap(), -1, &m);
        m.mutate("right", |e| e.x += 100.);
        let mut hooks = BindingHistoryHooks { text: NoHooks, hooks: &NO_BINDING_HOOKS };
        hooks.update_bound_elements("right", &mut m, &FxHashSet::default());
        let after = get_point_at_index_global_coordinates(m.get("a").unwrap(), -1, &m);
        close(after[0], before[0] + 100., 6);
    }

    #[test]
    fn restore_migrates_v1_bindings() {
        setup();
        let r = json!({"type": "rectangle", "id": "r", "x": 100, "y": 100, "width": 100, "height": 100, "strokeWidth": 2});
        let inside = json!({"type": "arrow", "id": "a", "x": 150, "y": 150, "points": [[0, 0], [200, 0]], "width": 200, "height": 0,
            "startBinding": {"elementId": "r", "focus": 0.2, "gap": 4}});
        let out = restore_elements(Some(&json!([r, inside])), None, &RestoreOpts { repair_bindings: true, ..Default::default() });
        let b = out[1].linear().unwrap().start_binding.clone().unwrap();
        assert_eq!((b.element_id.as_str(), b.mode, b.fixed_point), ("r", BindMode::Inside, [0.5001, 0.5001]));
        let outside = json!({"type": "arrow", "id": "a", "x": 205, "y": 150, "points": [[0, 0], [200, 0]], "width": 200, "height": 0,
            "startBinding": {"elementId": "r", "focus": 0, "gap": 5}});
        let out = restore_elements(Some(&json!([r, outside])), None, &RestoreOpts { repair_bindings: true, ..Default::default() });
        let b = out[1].linear().unwrap().start_binding.clone().unwrap();
        assert_eq!((b.mode, b.fixed_point), (BindMode::Orbit, [1., 0.5001]));
    }

    #[test]
    fn global_fixed_points_and_side_midpoints() {
        setup();
        let mut r = rect("r", 0., 0., 100., 50.);
        r.angle = PI / 2.;
        let mut a = arrow("a", 200., 200., vec![[0., 0.], [100., 0.]]);
        a.linear_mut().unwrap().start_binding = Some(FixedPointBinding { element_id: "r".into(), fixed_point: [1., 0.5001], mode: BindMode::Orbit });
        let m = vec![r, a.clone()];
        let [s, e] = get_global_fixed_points(&a, &m);
        close(s[0], 50., 2); close(s[1], 75., 2);
        assert_eq!(e, [300., 200.]);
        let side = get_binding_side_mid_point(a.linear().unwrap().start_binding.as_ref().unwrap(), &m).unwrap();
        close(side[0], 50., 1); close(side[1], 75., 1);
        let _ = m.get_element("r");
    }
}
