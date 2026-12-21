use super::common::{M, close, rect, setup};
use fdl_core::board::actions::*;
use fdl_core::board::app_state::{ActiveTool, AppState, ToolType};
use fdl_core::board::binding::NO_BINDING_HOOKS;
use fdl_core::board::bounds::*;
use fdl_core::board::charts::*;
use fdl_core::board::collision::*;
use fdl_core::board::color::{Rgba, apply_dark_mode_filter, parse_color, remove_dark_mode_filter, rgb_to_hex};
use fdl_core::board::consts::{DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE, font_family as ff};
use fdl_core::board::convert_to_shape::*;
use fdl_core::board::display::{DisplayItem, Paint, RenderOpts, element_display, text_run, theme_color};
use fdl_core::board::drag::{DragNewOpts, drag_new_element};
use fdl_core::board::export_svg::{SvgExportOpts, export_to_svg};
use fdl_core::board::font_subset::{covers, mapped_chars, subset};
use fdl_core::board::grid::*;
use fdl_core::board::laser::*;
use fdl_core::board::math::*;
use fdl_core::board::new_element::*;
use fdl_core::board::rough::{self, Drawable, FillStyle as RoughFill, Op, OpSetType, Options};
use fdl_core::board::scene::Scene;
use fdl_core::board::scrollbars::*;
use fdl_core::board::snapping::*;
use fdl_core::board::text_measure::*;
use fdl_core::board::types::{Arrowhead, BindMode, Element, ElementType, FillStyle, Roundness, StrokeStyle, TextAlign};
use fdl_core::board::viewport::*;
use serde_json::Value;
use std::sync::LazyLock;

static EXCALIFONT: &[u8] = include_bytes!("../../../../assets/fonts/excalidraw/Excalifont-Regular.ttf");
static NUNITO: &[u8] = include_bytes!("../../../../assets/fonts/excalidraw/Nunito-Medium.ttf");
static XIAOLAI: LazyLock<Vec<u8>> = LazyLock::new(|| miniz_oxide::inflate::decompress_to_vec_zlib(include_bytes!("../../../../assets/fonts/excalidraw/Xiaolai-Regular.ttf.zlib")).unwrap());

#[test]
fn live_math_primitives_and_geometry_invariants() {
    assert_eq!((clamp(5., 0., 10.), clamp(-2., 0., 10.), clamp(15., 0., 10.)), (5., 0., 10.));
    assert_eq!((round(1.236, 2, RoundFn::Round), round_to_step(13., 5., RoundFn::Round)), (1.24, 15.));
    assert!(close(radians_difference(0.1, 2. * PI - 0.1), 0.2, 1e-9));
    assert!(radians_between_angles(0., 3. * PI / 2., PI / 2.));
    assert!(points_equal(point_rotate_rads([1., 0.], [0., 0.], PI / 2.), [0., 1.], 1e-9));
    assert_eq!(vector_normalize([0., 0.]), [0., 0.]);
    assert!(ranges_overlap([0., 5.], [5., 10.]) && !ranges_overlap([0., 4.], [5., 10.]));
    assert_eq!(range_intersection([0., 5.], [3., 8.]), Some([3., 5.]));

    assert_eq!(lines_intersect_at([[0., 0.], [10., 10.]], [[0., 10.], [10., 0.]]), Some([5., 5.]));
    assert_eq!(lines_intersect_at([[0., 0.], [10., 0.]], [[0., 1.], [10., 1.]]), None);
    assert_eq!(segments_intersect_at([[0., 0.], [10., 10.]], [[0., 10.], [10., 0.]]), Some([5., 5.]));
    assert!(close(distance_to_line_segment([5., 3.], [[0., 0.], [10., 0.]]), 3., 1e-9));
    assert!(close(line_segments_distance([[0., 0.], [10., 0.]], [[0., 4.], [10., 4.]]), 4., 1e-9));

    let sq = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    assert!(polygon_includes_point([5., 5.], &sq) && !polygon_includes_point([15., 5.], &sq));
    assert!(polygon_includes_point_non_zero([5., 5.], &sq));
    assert_eq!(polygon_area(&sq, PRECISION), 100.);
    assert_eq!(convex_hull(&[[0., 0.], [5., 5.], [10., 0.], [10., 10.], [0., 10.]]).len(), 4);
    assert!(triangle_includes_point([[0., 0.], [10., 0.], [0., 10.]], [2., 2.]));
    assert!(close(ellipse_distance_from_point([15., 0.], ellipse([0., 0.], 10., 10.)), 5., 1e-6));
    assert_eq!(ellipse_segment_intercept_points(ellipse([0., 0.], 10., 5.), [[-20., 0.], [20., 0.]]).len(), 2);

    let curve: Curve = [[0., 0.], [0., 10.], [10., 10.], [10., 0.]];
    assert_eq!(bezier_equation(curve, 0.), [0., 0.]);
    assert_eq!(bezier_equation(curve, 1.), [10., 0.]);
    assert!(curve_tangent(curve, 0.5)[0] > 0. && curve_length(curve) > 10.);
    assert!(close(curve_point_distance([[-50., -50.], [10., -50.], [10., 50.], [50., 50.]], [0., 0.], 1e-3), 6.695873043213627, 1e-2));
}

#[test]
fn element_bounds_hit_testing_and_intersections() {
    setup();
    let mut r = rect("r", 10., 20., 100., 50.);
    let map = vec![r.clone()];
    assert_eq!(get_element_absolute_coords(&r, &map, false), [10., 20., 110., 70., 60., 45.]);
    assert!(is_point_in_element([60., 45.], &r, &map) && !is_point_in_element([200., 45.], &r, &map));
    assert!(is_point_on_element_outline([10., 45.], &r, &map, 2.));

    r.angle = PI / 2.;
    let map_rot = vec![r.clone()];
    let b = get_element_bounds(&r, &map_rot, false);
    assert!(close(b[2] - b[0], 50., 1e-6) && close(b[3] - b[1], 100., 1e-6));
    assert!(is_point_in_element([60., 45.], &r, &map_rot));

    let e = new_element(ElementType::Ellipse, ElementOpts { x: 0., y: 0., width: 100., height: 50., ..Default::default() });
    let d = new_element(ElementType::Diamond, ElementOpts { x: 0., y: 0., width: 100., height: 100., ..Default::default() });
    assert!(is_point_in_element([50., 25.], &e, &vec![e.clone()]) && !is_point_in_element([2., 2.], &e, &vec![e.clone()]));
    assert!(is_point_in_element([50., 50.], &d, &vec![d.clone()]) && !is_point_in_element([5., 5.], &d, &vec![d.clone()]));
    assert_eq!(intersect_element_with_line_segment(&rect("b", 0., 0., 100., 100.), &Scene::default(), [[-50., 50.], [150., 50.]], 0., false).len(), 2);

    let a = new_arrow_element(ElementOpts { x: 0., y: 0., width: 100., height: 0., ..Default::default() }, vec![[0., 0.], [100., 0.]], None, Some(Arrowhead::Arrow), false, None);
    let hit = hit_element_itself(&HitTestArgs::new([50., 0.], &a, 10., &vec![a.clone()]));
    assert!(hit);
}

#[test]
fn roughjs_golden_fixture_display_and_dark_mode() {
    let fixture: Value = serde_json::from_str(include_str!("../fixtures/board/rough.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 80);
    let mut ops_checked = 0;
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let a = c["args"].as_array().unwrap();
        let n = |i: usize| a[i].as_f64().unwrap();
        let m = c["options"].as_object().unwrap();
        let mut o = Options::default();
        if let Some(x) = m.get("seed").and_then(Value::as_f64) { o.seed = x as i64; }
        if let Some(x) = m.get("roughness").and_then(Value::as_f64) { o.roughness = x; }
        if let Some(x) = m.get("bowing").and_then(Value::as_f64) { o.bowing = x; }
        if let Some(x) = m.get("strokeWidth").and_then(Value::as_f64) { o.stroke_width = x; }
        if let Some(x) = m.get("curveFitting").and_then(Value::as_f64) { o.curve_fitting = x; }
        if let Some(x) = m.get("fillWeight").and_then(Value::as_f64) { o.fill_weight = x; }
        if let Some(x) = m.get("hachureGap").and_then(Value::as_f64) { o.hachure_gap = x; }
        if let Some(x) = m.get("hachureAngle").and_then(Value::as_f64) { o.hachure_angle = x; }
        if let Some(x) = m.get("zigzagOffset").and_then(Value::as_f64) { o.zigzag_offset = x; }
        if let Some(x) = m.get("dashOffset").and_then(Value::as_f64) { o.dash_offset = x; }
        if let Some(x) = m.get("dashGap").and_then(Value::as_f64) { o.dash_gap = x; }
        if let Some(x) = m.get("simplification").and_then(Value::as_f64) { o.simplification = Some(x); }
        if let Some(x) = m.get("disableMultiStroke").and_then(Value::as_bool) { o.disable_multi_stroke = x; }
        if let Some(x) = m.get("disableMultiStrokeFill").and_then(Value::as_bool) { o.disable_multi_stroke_fill = x; }
        if let Some(x) = m.get("preserveVertices").and_then(Value::as_bool) { o.preserve_vertices = x; }
        if let Some(x) = m.get("fill").and_then(Value::as_str) { o.fill = Some(x.into()); }
        if let Some(d) = m.get("strokeLineDash").and_then(Value::as_array) { o.stroke_line_dash = Some(d.iter().filter_map(Value::as_f64).collect()); }
        if let Some(s) = m.get("fillStyle").and_then(Value::as_str) {
            o.fill_style = match s {
                "solid" => RoughFill::Solid, "zigzag" => RoughFill::Zigzag, "cross-hatch" => RoughFill::CrossHatch,
                "dots" => RoughFill::Dots, "dashed" => RoughFill::Dashed, "zigzag-line" => RoughFill::ZigzagLine, _ => RoughFill::Hachure,
            };
        }
        let pts = |v: &Value| v.as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect::<Vec<_>>();
        let d: Drawable = match c["call"].as_str().unwrap() {
            "rectangle" => rough::rectangle(n(0), n(1), n(2), n(3), &o),
            "ellipse" => rough::ellipse(n(0), n(1), n(2), n(3), &o),
            "circle" => rough::circle(n(0), n(1), n(2), &o),
            "line" => rough::line(n(0), n(1), n(2), n(3), &o),
            "linearPath" => rough::linear_path(&pts(&a[0]), &o),
            "polygon" => rough::polygon(&pts(&a[0]), &o),
            "curve" => rough::curve(&pts(&a[0]), &o),
            "path" => rough::path(a[0].as_str().unwrap(), &o),
            "arc" => rough::arc(n(0), n(1), n(2), n(3), n(4), n(5), a[6].as_bool().unwrap(), &o),
            other => panic!("unknown call {other}"),
        };
        let sets = c["sets"].as_array().unwrap();
        assert_eq!(d.sets.len(), sets.len(), "{name}");
        for (ours, theirs) in d.sets.iter().zip(sets) {
            let ty = match ours.ty { OpSetType::Path => "path", OpSetType::FillPath => "fillPath", OpSetType::FillSketch => "fillSketch" };
            assert_eq!(ty, theirs["type"].as_str().unwrap(), "{name}");
            let ops = theirs["ops"].as_array().unwrap();
            assert_eq!(ours.ops.len(), ops.len(), "{name}");
            for (op, t) in ours.ops.iter().zip(ops) {
                let t = t.as_array().unwrap();
                let (kind, data) = match *op {
                    Op::Move(p) => ("move", p.to_vec()),
                    Op::LineTo(p) => ("lineTo", p.to_vec()),
                    Op::BCurveTo(x, y, z) => ("bcurveTo", vec![x[0], x[1], y[0], y[1], z[0], z[1]]),
                };
                assert_eq!(kind, t[0].as_str().unwrap(), "{name}");
                for (k, v) in data.iter().enumerate() { assert!(close(*v, t[k + 1].as_f64().unwrap(), 1e-6), "{name}"); }
                ops_checked += 1;
            }
        }
    }
    assert!(ops_checked > 7000);

    let s = rough::path_data::normalize(&rough::path_data::absolutize(&rough::path_data::parse_path("m10 10 h5 v5 l-5 0 z")));
    assert_eq!(s.iter().map(|g| g.key).collect::<String>(), "MLLLZ");
    assert!(rough::path_data::parse_path("M0 0 L 5").is_empty());

    let e = new_element(ElementType::Rectangle, ElementOpts { width: 100., height: 80., seed: Some(5), stroke_color: "#1e1e1e".into(), background_color: "#a5d8ff".into(), fill_style: FillStyle::Hachure, stroke_width: 2., stroke_style: StrokeStyle::Dotted, roundness: Some(Roundness { kind: 3, value: None }), ..Default::default() });
    let disp = element_display(&e, &vec![e.clone()], M, &RenderOpts::default()).unwrap();
    assert_eq!(disp.items.len(), 2);
    assert!(matches!(&disp.items[1], DisplayItem::Path { stroke: Some(st), .. } if st.width == 2.5));

    assert_eq!(apply_dark_mode_filter(parse_color("#ffffff").unwrap()), Rgba::rgb(0x12, 0x12, 0x12));
    assert_eq!(apply_dark_mode_filter(parse_color("#000000").unwrap()), Rgba::rgb(0xed, 0xed, 0xed));
    let shadow = Rgba::BLACK.with_alpha(0.16);
    assert_eq!(theme_color(shadow, ElementType::StickyNote, true), shadow);
    for c in ["#1e1e1e", "#ffffff", "#ffc9c9", "#a5d8ff"] {
        let p = parse_color(c).unwrap();
        let back = remove_dark_mode_filter(apply_dark_mode_filter(p));
        assert!((p.r as i32 - back.r as i32).abs() <= 3 && (p.g as i32 - back.g as i32).abs() <= 3 && (p.b as i32 - back.b as i32).abs() <= 3);
    }
    assert_eq!(rgb_to_hex(Rgba { r: 0, g: 0, b: 0, a: 128 }), "#00000080");
}

#[test]
fn font_metrics_subsetting_and_svg_inlining() {
    assert_eq!((DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE), (ff::EXCALIFONT, 20.));
    let u16_at = |d: &[u8], o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let table = |font: &'static [u8], tag: &[u8; 4]| {
        let n = u16_at(font, 4) as usize;
        let r = (0..n).map(|i| 12 + i * 16).find(|&r| &font[r..r + 4] == tag).unwrap();
        let at = |o: usize| u32::from_be_bytes(font[o..o + 4].try_into().unwrap()) as usize;
        &font[at(r + 8)..at(r + 8) + at(r + 12)]
    };
    for (font, family) in [(EXCALIFONT, ff::EXCALIFONT), (NUNITO, ff::NUNITO)] {
        let m = font_metrics(family);
        assert_eq!(u16_at(table(font, b"head"), 18) as f64, m.units_per_em);
        assert_eq!(u16_at(table(font, b"hhea"), 4) as i16 as f64, m.ascender);
    }
    assert!(close(get_vertical_offset(ff::EXCALIFONT, 20., 25.), 17.62, 1e-9));
    assert_eq!(get_font_family_string(ff::EXCALIFONT), "Excalifont, Xiaolai, sans-serif, Segoe UI Emoji");
    let run = text_run("one\ntwo", 100., ff::EXCALIFONT, 20., 1.25, TextAlign::Center, Paint::CanvasBackground);
    assert_eq!(run.lines.len(), 2);
    assert!(close(run.lines[1].baseline, 42.62, 1e-9));

    for (font, chars, keep) in [(EXCALIFONT, "Hello, wörld!", true), (XIAOLAI.as_slice(), "你好，世界한국어", false)] {
        let cs: Vec<char> = chars.chars().collect();
        let sub = subset(font, &cs, keep).unwrap();
        assert!(sub.len() < font.len() / 2);
        let mut got = mapped_chars(&sub);
        got.sort();
        let mut want: Vec<char> = cs.into_iter().filter(|&c| covers(font, c)).collect();
        want.sort();
        want.dedup();
        assert_eq!(got, want);
    }
    assert!(subset(EXCALIFONT, &['中'], true).is_none());

    fn source(family: u32) -> Option<&'static [u8]> {
        match family { ff::EXCALIFONT => Some(EXCALIFONT), ff::NUNITO => Some(NUNITO), XIAOLAI_FALLBACK => Some(XIAOLAI.as_slice()), _ => None }
    }
    set_font_source(source);
    let els = vec![new_text_element(TextOpts { text: "Hi 你好".into(), font_family: Some(ff::EXCALIFONT), ..Default::default() }, ElementOpts::at(0., 0.), M)];
    let svg = export_to_svg(&els, &Default::default(), M, &SvgExportOpts::default());
    assert!(svg.contains("src: url(data:font/ttf;base64,") && svg.contains("Xiaolai"));
}

#[test]
fn charts_parsing_and_rendering_matrix() {
    for (input, expect_ok) in [
        ("a\t1\nb\t2\nc\t3", true),
        ("Month,Sales\nJan,10\nFeb,20\nMar,30", true),
        ("1\n2\n3", true),
        ("Q1\t10\t20\nQ2\t30\t40", true),
        ("a\t$1,234.50\nb\t-500", true),
        ("just some plain text", false),
        ("a\tb\nc\td", false),
        ("", false),
    ] {
        assert_eq!(try_parse_spreadsheet(input).is_ok(), expect_ok, "{input:?}");
    }
    let sp = try_parse_spreadsheet("Month\tSales\nJan\t10\nFeb\t-5\nMar\t25").unwrap();
    for ty in [ChartType::Bar, ChartType::Line] {
        let els = render_spreadsheet(M, ty, &sp, 0., 0., None).unwrap();
        assert!(!els.is_empty());
        assert!(els.iter().all(|e| e.x.is_finite() && e.y.is_finite() && e.width.is_finite() && e.height.is_finite()));
    }
}

#[test]
fn autoshape_fixture_pca_binding_and_preview() {
    let fx: Value = serde_json::from_str(include_str!("../fixtures/board/autoshape.json")).unwrap();
    let pts = |v: &Value| v.as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect::<Vec<_>>();
    for s in fx["strokes"].as_array().unwrap() {
        let name = s["name"].as_str().unwrap();
        let p = pts(&s["points"]);
        let r = recognize_shape(&p, false, 1.);
        assert_eq!(r.ty.as_str(), s["type"], "{name}");
        assert_eq!(recognize_shape(&p, true, 1.).ty.as_str(), s["afterArrow"], "{name}");
        assert_eq!(recognize_shape(&p, false, 0.1).ty.as_str(), s["zoomedOut"], "{name}");
    }
    for c in fx["pca"].as_array().unwrap() {
        let p = pts(&c["points"]);
        let a = principal_axes(&p);
        assert!(close(elongation(&a), c["elongation"].as_f64().unwrap(), 1e-6));
        assert!(close(polygon_area(&convex_hull(&p), PRECISION), c["hullArea"].as_f64().unwrap(), 1e-6));
    }

    let seg = |from: Point, to: Point, steps: usize| (0..=steps).map(|i| [from[0] + (to[0] - from[0]) * i as f64 / steps as f64, from[1] + (to[1] - from[1]) * i as f64 / steps as f64]).collect::<Vec<_>>();
    let mut rect_p = vec![];
    let mut i = 100.; while i <= 300. { rect_p.push([i, 100.]); i += 10.; }
    let mut i = 100.; while i <= 220. { rect_p.push([300., i]); i += 10.; }
    let mut i = 300.; while i >= 100. { rect_p.push([i, 220.]); i -= 10.; }
    let mut i = 220.; while i >= 100. { rect_p.push([100., i]); i -= 10.; }
    let mut s = Scene::default();
    let id = finalize_draw_shape(&mut s, &rect_p, None, &AppState::default(), &NO_BINDING_HOOKS).unwrap();
    assert_eq!(s.get_element(&id).unwrap().ty(), ElementType::Rectangle);
    assert!(finalize_draw_shape(&mut s, &[[100., 100.], [105., 102.], [110., 100.]], None, &AppState::default(), &NO_BINDING_HOOKS).is_none());

    let (a, b) = (rect("a", 100., 100., 100., 100.), rect("b", 400., 400., 100., 100.));
    let mut sb = Scene::new(vec![a.clone(), b.clone()]);
    let aid = finalize_draw_shape(&mut sb, &seg([150., 150.], [450., 450.], 30), None, &AppState::default(), &NO_BINDING_HOOKS).unwrap();
    let arr = sb.get_element(&aid).unwrap();
    assert!(arr.is_arrow());
    let l = arr.linear().unwrap();
    assert_eq!((l.start_binding.as_ref().unwrap().mode, l.end_binding.as_ref().unwrap().mode), (BindMode::Orbit, BindMode::Orbit));
    assert!(draw_shape_preview(&rect_p, &AppState::default(), &Scene::default(), &[], None).unwrap().opacity == ELEMENT_PENDING_DRAW_SHAPE_OPACITY);
}

#[test]
fn canvas_aids_viewport_snapping_and_laser_trails() {
    setup();
    let ls = grid_lines(20., 5., 0., 0., 1., 200., 100., 2.);
    assert_eq!(ls.iter().filter(|l| l.vertical && l.bold).map(|l| l.pos).collect::<Vec<_>>(), [0., 100., 200.]);
    assert!(grid_lines(20., 5., 0., 0., 0.4, 400., 400., 2.).iter().all(|l| l.bold));
    assert_eq!((dash_coverage(0, 3., 3.), dash_coverage(3, 3., 3.), dash_coverage(1, 1.5, 2.5)), (1., 0., 0.5));

    let v = Viewport { scroll_x: 0., scroll_y: 0., zoom: 1. };
    let c = Canvas { offset_left: 40., offset_top: 30., width: 1000., height: 800. };
    assert_eq!(get_scroll_bars(Some([100., 100., 200., 200.]), 1000., 500., v), ScrollBars::default());
    let sb = get_scroll_bars(Some([1000., 0., 2000., 500.]), 1000., 500., v);
    assert_eq!(drag_scroll_bar(v, &sb, true, 10.).scroll_x, -40.);

    let anchor = [333., 211.];
    let before = viewport_coords_to_scene_coords(anchor, v, c);
    let next = zoom_by_pinch(anchor[0], anchor[1], 0.25, v, c);
    let after = viewport_coords_to_scene_coords(anchor, next, c);
    assert!(close(before[0], after[0], 1e-6) && close(before[1], after[1], 1e-6));
    assert_eq!(zoom_by_pinch(anchor[0], anchor[1], f64::NAN, v, c), v);
    assert_eq!(zoom_in(Viewport { zoom: 30., ..v }, c, None, None).zoom, 30.);
    assert_eq!(zoom_out(Viewport { zoom: 0.1, ..v }, c, None, None).zoom, 0.1);
    let sc = ScrollConstraints { x: 0., y: 0., width: 1000., height: 1000., lock_scroll: true, lock_zoom: true, zoom: 0.5, offsets: None, overscroll: 0. };
    assert_eq!(constrain_scroll_state(Viewport { scroll_x: 50., scroll_y: -5000., zoom: 0.2 }, Canvas { width: 100., height: 100., ..Default::default() }, Some(&sc), 0.), Viewport { scroll_x: 0., scroll_y: -800., zoom: 0.5 });

    let app = AppState { objects_snap_mode_enabled: true, active_tool: ActiveTool { ty: ToolType::Rectangle, locked: false, from_selection: false, last_active_tool: None }, ..Default::default() };
    let mut scene = Scene::new(vec![rect("a", 0., 0., 100., 50.)]);
    let els: Vec<Element> = scene.non_deleted_elements().cloned().collect();
    let ctx = SnapCtx { app: &app, width: 1000., height: 1000., dragging_selection: false };
    let (offset, lines) = get_snap_lines_at_pointer(&els, &ctx, [103., 52.], None, &scene);
    assert_eq!((offset, lines.len()), ([-3., -2.], 4));
    let b = rect("b", 103., 52., 0., 0.);
    scene.insert_element(b);
    let mut o = DragNewOpts::new(ToolType::Rectangle, [103., 52.], [200., 150.], 1.);
    o.origin_offset = Some(offset);
    drag_new_element(&mut scene, "b", &o, M);
    assert_eq!((scene.get_element("b").unwrap().x, scene.get_element("b").unwrap().y), (100., 50.));

    let locked_els = vec![rect("a", 0., 0., 10., 10.), rect("b", 20., 0., 10., 10.)];
    let res = action_toggle_element_lock(&locked_els, &AppState { selected_element_ids: ["a".into(), "b".into()].into(), ..Default::default() });
    let (lels, lapp) = (res.elements.unwrap(), res.app_state.unwrap());
    let g = lapp.active_locked_id.clone().unwrap();
    let unlocked = action_unlock_popup(&lels, &lapp, &g);
    assert!(unlocked.elements.unwrap().iter().all(|e| !e.locked && e.group_ids.is_empty()));

    let mut trails = LaserTrails::default();
    assert!(!trails.is_active());
    trails.start_path(0., 0., 0.);
    for i in 1..25 { trails.add_point_to_path(i as f64 * 4., 0., i as f64 * 8.); }
    assert!(trails.frame(200., 1.).is_some_and(|f| !f[0].is_empty()));
    trails.end_path();
    assert!(trails.is_active());
    assert!(trails.frame(1500., 1.).is_some_and(|f| f.iter().all(|o| o.is_empty())));
    assert!(!trails.is_active());
    assert_eq!(get_svg_path_from_stroke(&[[0., 0.], [10., 0.], [10., 10.], [0., 10.]], true).len(), 4);
}
