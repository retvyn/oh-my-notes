use super::common::{M, arrow, bind_text, close, opts, rect, setup, shape, text_el};
use fdl_core::board::actions::*;
use fdl_core::board::app_state::AppState;
use fdl_core::board::binding::NO_BINDING_HOOKS;
use fdl_core::board::bounds::is_frame_clippable;
use fdl_core::board::color::Rgba;
use fdl_core::board::consts::*;
use fdl_core::board::display::{Paint, text_run};
use fdl_core::board::export_svg::{SvgExportOpts, export_to_svg};
use fdl_core::board::frame::is_cursor_in_frame;
use fdl_core::board::fuzzy::{filter, haystack, palette_query};
use fdl_core::board::handles::{HandleType, OmitSides, PointerType, get_transform_handles};
use fdl_core::board::history::{ElementMap, HistoryHooks};
use fdl_core::board::list_marker::{advance_duplicated_list_markers, apply_list_marker_advances};
use fdl_core::board::math::point_rotate_rads;
use fdl_core::board::new_element::*;
use fdl_core::board::resize::*;
use fdl_core::board::restore::{RestoreOpts, restore_elements};
use fdl_core::board::scene::Scene;
use fdl_core::board::search::*;
use fdl_core::board::sticky::*;
use fdl_core::board::text::*;
use fdl_core::board::text_edit::*;
use fdl_core::board::text_measure::*;
use fdl_core::board::text_tool::*;
use fdl_core::board::text_wrapping::*;
use fdl_core::board::types::*;
use fdl_core::board::utils::array_to_map;
use fdl_core::board::viewport::{Canvas, Offsets, Viewport};
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;

fn view(width: f64, zoom: f64) -> EditView {
    EditView { viewport: Viewport { scroll_x: 0., scroll_y: 0., zoom }, canvas: Canvas { offset_left: 0., offset_top: 0., width, height: 800. } }
}

#[test]
fn text_wrapping_and_caret_alignment_across_scripts() {
    setup();
    let f = Font::new(20., DEFAULT_FONT_FAMILY);
    for (input, max_w, expected) in [
        ("Hello World!", 80., "Hello\nWorld!"),
        ("Supercalifragilistic", 60., "Superc\nalifra\ngilist\nic"),
        ("one   two   three", 70., "one\ntwo\nthree"),
        ("第一行\n第二行", 100., "第一行\n第二行"),
        ("中文没有空格也会在字之间换行，标点不在行首。", 60., "中文没有空格\n也会在字之间\n换行，标点不\n在行首。"),
        ("", 50., ""),
    ] {
        assert_eq!(wrap_text(M, input, f, max_w), expected, "{input:?}");
    }
    let kinsoku = wrap_text(M, "一二三四五六，七八九十。完", f, 60.);
    assert!(!kinsoku.lines().any(|l| l.starts_with('，') || l.starts_with('。')), "{kinsoku:?}");

    let tb = TextBox { x: 0., y: 0., width: 50., height: 50., angle: 0., line_height_px: 25., align: TextAlign::Left, font: f };
    assert_eq!(caret_index_at(M, &tb, "Hello World", [32., 30.], true), 9);
    assert_eq!(caret_index_at(M, &tb, "Hello World", [-5., 5.], true), 0);

    let run = text_run("مرحبا", 200., 5, 20., 1.25, TextAlign::Left, Paint::Color(Rgba::rgb(0, 0, 0)));
    assert!(run.rtl && run.lines[0].x == 200.);
    let mut rtl = text_el("rtl", "مرحبا", 10., 20.);
    rtl.width = 200.;
    let svg = export_to_svg(&[rtl], &BTreeMap::new(), M, &SvgExportOpts::default());
    assert!(svg.contains(r#"text-anchor="end""#) && svg.contains(r#"direction="rtl""#));
    let rtl_tb = TextBox { x: 0., y: 0., width: 200., height: 25., angle: 0., align: TextAlign::Left, font: Font::new(20., 5), line_height_px: 25. };
    assert_eq!(caret_index_at(M, &rtl_tb, "مرحبا", [199., 10.], false), 0);
}

#[test]
fn bound_text_lifecycle_alignment_resizing_and_editor_parity() {
    setup();
    let mut c = rect("c", 10., 20., 90., 75.);
    let t = text_el("t", "Online whiteboard collaboration made easy", 0., 0.);
    let mut scene = Scene::new(vec![c.clone(), t.clone()]);
    assert!(can_bind_text(&[scene.get_element("c").unwrap(), scene.get_element("t").unwrap()], &scene));
    bind_text_to_container(&mut scene, "t", "c", M);
    assert!(scene.get_element("t").unwrap().text().unwrap().text.contains('\n'));
    assert!(can_unbind_text(&[scene.get_element("c").unwrap()]));
    assert_eq!(unbind_text(&mut scene, "c", M).as_deref(), Some("t"));
    assert_eq!((scene.get_element("c").unwrap().height, scene.get_element("t").unwrap().container_id()), (75., None));

    for (a, v, ex, ey) in [
        (TextAlign::Left, VerticalAlign::Top, 15., 25.),
        (TextAlign::Center, VerticalAlign::Middle, 30., 45.),
        (TextAlign::Right, VerticalAlign::Bottom, 45., 65.),
    ] {
        setup();
        let mut r = rect("r", 10., 20., 90., 75.);
        let lbl = new_text_element(TextOpts { text: "".into(), container_id: Some("r".into()), text_align: Some(a), vertical_align: Some(v), ..Default::default() }, ElementOpts { id: Some("tl".into()), ..ElementOpts::at(55., 57.5) }, M);
        bind_text(&mut r, &lbl);
        let mut s = Scene::new(vec![r, lbl]);
        let mut ed = TextEditSession::new(&s, "tl", false);
        ed.on_change(&mut s, M, "Hello", 760., &view(800., 1.));
        let out = ed.submit(&mut s, M, "Hello", false, 760.).unwrap();
        assert!(!out.is_deleted);
        let cur = s.get_element("tl").unwrap().clone();
        redraw_text_bounding_box(&mut s, &cur, Some("r"), M);
        let got = s.get_element("tl").unwrap();
        assert_eq!([got.x, got.y], [ex, ey], "{a:?} {v:?}");
    }

    setup();
    let mut r = rect("r", 10., 20., 90., 75.);
    let lbl = new_text_element(TextOpts { text: "".into(), container_id: Some("r".into()), ..Default::default() }, ElementOpts { id: Some("tl".into()), ..ElementOpts::at(55., 57.5) }, M);
    bind_text(&mut r, &lbl);
    let mut s = Scene::new(vec![r, lbl]);
    let mut ed = TextEditSession::new(&s, "tl", false);
    ed.on_change(&mut s, M, "   ", 760., &view(800., 1.));
    let out = ed.submit(&mut s, M, "   ", false, 760.).unwrap();
    assert!(out.is_deleted && s.get_element("tl").unwrap().is_deleted && s.get_element("r").unwrap().bound_elements == Some(vec![]));

    setup();
    c = rect("c2", 0., 0., 200., 100.);
    let l = new_text_element(TextOpts { text: "Hello World!".into(), container_id: Some("c2".into()), text_align: Some(TextAlign::Center), vertical_align: Some(VerticalAlign::Middle), ..Default::default() }, ElementOpts { id: Some("l2".into()), ..Default::default() }, M);
    bind_text(&mut c, &l);
    let mut map = ElementMap::from_slice(&[c, l]);
    map.mutate("c2", |e| e.width = 90.);
    TextHooks(M).redraw_text_bounding_box("l2", "c2", &mut map);
    assert_eq!(map.get("l2").unwrap().text().unwrap().text, "Hello\nWorld!");

    setup();
    let mut ts = Scene::new(vec![text_el("tw", "Excalidraw\neditor\nis great!", 0., 0.)]);
    let orig: Vec<Element> = ts.non_deleted_elements().cloned().collect();
    let e = ts.get_element("tw").unwrap().clone();
    let hc = get_transform_handles(&e, 1., &ts, PointerType::Mouse, OmitSides::default()).get(HandleType::E).unwrap();
    let (cx, cy) = (hc[0] + hc[2] / 2., hc[1] + hc[3] / 2.);
    let off = get_resize_offset_xy(Some(HandleType::E), &[&e], &ts, cx, cy);
    transform_elements(&orig, HandleType::E, &["tw".into()], &mut ts, TransformOpts::default(), [cx - 40. - off[0], cy - off[1]], [0., 0.], M, &NO_BINDING_HOOKS);
    assert!(!ts.get_element("tw").unwrap().text().unwrap().auto_resize);
}

#[test]
fn sticky_note_layout_safety_footer_ink_and_resize() {
    setup();
    for (bad, expect) in [(f64::NAN, STICKY_NOTE_FALLBACK_FONT_SIZE), (f64::INFINITY, STICKY_NOTE_FALLBACK_FONT_SIZE), (1e20, STICKY_NOTE_MAX_FONT_SIZE), (0., MIN_FONT_SIZE), (24., 24.)] {
        assert_eq!(normalize_sticky_note_font_size(bad), expect);
    }

    let make = |txt: &str| {
        let mut note = new_sticky_note_element(ElementOpts { id: Some("sn".into()), x: 100., y: 100., width: DEFAULT_STICKY_NOTE_SIZE, height: DEFAULT_STICKY_NOTE_SIZE, ..Default::default() }, Some(DEFAULT_STICKY_NOTE_SIZE));
        let label = new_text_element(TextOpts { text: txt.into(), original_text: Some(txt.into()), font_size: Some(28.), base_font_size: Some(28.), text_align: Some(TextAlign::Center), vertical_align: Some(VerticalAlign::Middle), container_id: Some("sn".into()), auto_resize: Some(true), ..Default::default() }, ElementOpts { id: Some("sl".into()), ..ElementOpts::at(225., 225.) }, M);
        bind_text(&mut note, &label);
        let mut s = Scene::new(vec![note, label]);
        let t = s.get_element("sl").unwrap().clone();
        redraw_text_bounding_box(&mut s, &t, Some("sn"), M);
        s
    };

    let mut s = make(&["abcdefghijklmnopqrstuvwx"; 40].join("\n"));
    let grown_h = s.get_element("sn").unwrap().height;
    assert!(grown_h > DEFAULT_STICKY_NOTE_SIZE && s.get_element("sl").unwrap().text().unwrap().font_size == STICKY_NOTE_MIN_FONT_SIZE);
    let orig: Vec<Element> = s.non_deleted_elements().cloned().collect();
    resize_single_element(DEFAULT_STICKY_NOTE_SIZE, grown_h - 100., "sn", &orig[0], &orig, &mut s, HandleType::N, SingleOpts { maintain_aspect_ratio: false, resize_from_center: false }, M, &NO_BINDING_HOOKS);
    assert!(close(s.get_element("sn").unwrap().height, grown_h, 0.01));

    let mut short = make("A");
    let orig: Vec<Element> = short.non_deleted_elements().cloned().collect();
    resize_single_element(40., 40., "sn", &orig[0], &orig, &mut short, HandleType::Se, SingleOpts { maintain_aspect_ratio: false, resize_from_center: false }, M, &NO_BINDING_HOOKS);
    let min = get_sticky_note_min_size(28., font_family::EXCALIFONT);
    assert_eq!((short.get_element("sn").unwrap().width, short.get_element("sn").unwrap().height), min);

    for angle in [0., std::f64::consts::FRAC_PI_4] {
        let mut rs = make("Last line");
        rs.mutate_element("sn", true, |e| e.angle = angle);
        rs.mutate_element("sl", true, |e| e.text_mut().unwrap().vertical_align = VerticalAlign::Bottom);
        let t = rs.get_element("sl").unwrap().clone();
        redraw_text_bounding_box(&mut rs, &t, Some("sn"), M);
        let (n, t) = (rs.get_element("sn").unwrap(), rs.get_element("sl").unwrap());
        let [_, cy] = point_rotate_rads([t.x + t.width / 2., t.y + t.height / 2.], [n.x + n.width / 2., n.y + n.height / 2.], -angle);
        assert!(close(cy + t.height / 2., n.y + n.height - STICKY_NOTE_PADDING - STICKY_NOTE_FOOTER_HEIGHT, 1e-5));
    }

    let mut sn = shape(ElementType::StickyNote, "f", 0., 0., DEFAULT_STICKY_NOTE_SIZE, DEFAULT_STICKY_NOTE_SIZE);
    sn.created = Some(1_748_606_400_000);
    assert!(get_sticky_note_footer(&sn, 1_788_868_800_000, 0).is_some());
    assert!(get_sticky_note_date_label(Some(8_640_000_000_000_001), false, 1_788_868_800_000, 0).is_none());

    let mut els = make("hi").into_elements();
    let prev_els = els.clone();
    let prev = array_to_map(&prev_els);
    els[0].stroke_color = "#1971c2".into();
    let synced = sync_sticky_note_ink(&els, &prev).unwrap();
    assert_eq!((synced[0].stroke_color.as_str(), synced[1].stroke_color.as_str()), ("#1971c2", "#1971c2"));

    let mut big = make("short").into_elements();
    big[1].text_mut().unwrap().original_text = ["abcdefghijklmnopqrstuvwx"; 40].join("\n");
    let out = relayout_sticky_notes(&big, &FxHashSet::from_iter(["sl".into()]), None, M);
    assert!(out[0].height > DEFAULT_STICKY_NOTE_SIZE);
    let raw = serde_json::Value::Array(big.iter().map(fdl_core::board::json::element_to_value).collect());
    let restored = restore_elements(Some(&raw), None, &RestoreOpts { repair_bindings: true, refresh_dimensions: Some(M), ..Default::default() });
    assert!(restored[0].height > DEFAULT_STICKY_NOTE_SIZE);
}

#[test]
fn list_marker_advancement_and_wrap_convert_actions() {
    setup();
    for (src, want) in [("1. foo", "2. foo"), ("(9) foo", "(10) foo"), ("A) foo", "B) foo"), ("viii) foo", "ix) foo"), ("7", "8"), ("1.5 kg", "1.5 kg"), ("2024", "2024")] {
        let mut s = Scene::new(vec![text_el("t", src, 0., 0.)]);
        let adv = advance_duplicated_list_markers(&["t".into()], &mut s, M);
        assert_eq!(s.get_element("t").unwrap().text().unwrap().original_text, want, "{src}");
        if !adv.is_empty() {
            apply_list_marker_advances(&adv, true, &mut s, M);
            assert_eq!(s.get_element("t").unwrap().text().unwrap().original_text, src);
        }
    }

    let mut a = AppState { selected_element_ids: ["r".into(), "t".into()].into(), ..Default::default() };
    let mut mem = WrapMemory::default();
    let els = vec![rect("r", 0., 0., 100., 100.), text_el("t", "hi", 300., 0.)];
    let res = action_toggle_wrap(&els, &a, &mut mem, M, &NO_BINDING_HOOKS);
    let els2 = res.elements.unwrap();
    a = res.app_state.unwrap();
    assert_eq!(els2.iter().find(|e| e.id == "t").unwrap().container_id(), Some("r"));
    let cache = ConversionCache::default();
    let sel_refs: Vec<&Element> = els2.iter().filter(|e| a.selected_element_ids.contains(&e.id)).collect();
    let ct = get_conversion_type_from_elements(&sel_refs);
    let conv = convert_element_types(&els2, &a, ct, Some(ConvertibleType::Ellipse), false, &cache, M, &NO_BINDING_HOOKS);
    assert_eq!(conv.elements.unwrap().iter().find(|e| e.id == "r").unwrap().ty(), ElementType::Ellipse);
}

#[test]
fn text_tool_hit_testing_selection_cycling_and_canvas_search() {
    setup();
    let filled = new_element(ElementType::Rectangle, ElementOpts { id: Some("outer".into()), background_color: "#ffc9c9".into(), fill_style: FillStyle::Solid, ..opts("outer", 50., 50., 300., 200.) });
    let inner = rect("inner", 100., 100., 200., 100.);
    let s_trans = Scene::new(vec![inner.clone(), rect("outer", 50., 50., 300., 200.)]);
    let s_fill = Scene::new(vec![inner, filled]);
    let find_at = |s: &Scene, p: [f64; 2]| {
        let th = |e: &Element| (e.stroke_width / 2. + 0.1).max(0.85 * DEFAULT_COLLISION_THRESHOLD);
        let cl = |e: &Element| e.frame_id.as_deref().and_then(|f| s.get_non_deleted_element(f)).is_some_and(|f| is_frame_clippable(e, s) && !is_cursor_in_frame(p[0], p[1], f, s));
        get_text_bindable_container_at_position(s.non_deleted_elements(), s, p, &th, &cl).map(|e| e.id.clone())
    };
    assert_eq!(find_at(&s_trans, [200., 150.]).as_deref(), Some("inner"));
    assert_eq!(find_at(&s_fill, [200., 150.]).as_deref(), Some("outer"));
    let s_arr = Scene::new(vec![arrow("arrow", 100., 200., vec![[0., 0.], [150., 0.]]), rect("shape", 50., 50., 300., 200.)]);
    assert_eq!(find_at(&s_arr, [175., 200.]).as_deref(), Some("arrow"));

    let mut box_el = rect("t", 100., 100., 300., 50.);
    let h = get_text_auto_resize_handle(&box_el, 1.).unwrap();
    assert!(is_point_hitting_text_auto_resize_handle(h.center, &box_el, 1.));
    box_el.height = 8.;
    assert!(get_text_auto_resize_handle(&box_el, 1.).is_none());

    let stack = [rect("bottom", 0., 0., 100., 100.), rect("middle", 10., 10., 100., 100.), rect("top", 20., 20., 100., 100.)];
    let hits: Vec<&Element> = stack.iter().collect();
    assert_eq!(get_selection_cycle_target(&hits, &[&stack[2]], None).map(|e| e.id.as_str()), Some("middle"));
    assert_eq!(get_selection_cycle_target(&hits, &[&stack[0]], None).map(|e| e.id.as_str()), Some("top"));

    let f = new_frame_element(opts("f", 0., 500., 400., 300.), Some("apple frame".into()));
    let els = [text_el("low", "apple", 0., 300.), f, text_el("high", "Apple pie", 0., -10.)];
    let (items, focus) = handle_search(&els, "apple", 1., M, |e| e.id == "low");
    assert_eq!(items.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["f", "high", "low"]);
    assert_eq!((focus, next_index(focus, items.len()), prev_index(Some(0), items.len())), (Some(2), Some(0), Some(2)));
    let c = Canvas { offset_left: 0., offset_top: 0., width: 1000., height: 800. };
    assert!(focus_viewport(&els[0], &items[2], Viewport { scroll_x: -5000., scroll_y: 0., zoom: 1. }, c, Offsets::default()).is_some());
    let hs: Vec<String> = [("矩形", "rectangle"), ("菱形", "diamond")].iter().map(|(zh, en)| haystack(zh, &[en, "toolbar"])).collect();
    assert_eq!((filter(&palette_query("rect"), &hs), filter(&palette_query("矩"), &hs)), (vec![0], vec![0]));
}
