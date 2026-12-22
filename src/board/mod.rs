pub mod action;
pub mod canvas;
pub mod chrome;
pub mod eye_dropper;
pub mod find;
pub mod fonts;
pub mod font_hint;
pub mod frame_name;
pub mod keys;
pub mod library;
pub mod links;
pub mod note_card;
pub mod overlay;
pub mod prefs;
pub mod render;
pub mod run;
pub mod text_editor;
pub mod tools;

pub use fdl_core::board::*;

use crate::whiteboard::Board;
use action::{BoardAction, Tool};
use app_state::{AppState, SelectedLinearElement, ToolType};
use flowchart::{FlowChartCreator, FlowChartNavigator};
use gpui::prelude::FluentBuilder;
use gpui::*;
use history::{CaptureUpdateAction, History, Store};
use linear::{LinearElementEditor, SuggestedBinding};
use render::GpuiMeasure;
use rustc_hash::FxHashMap;
use scene::Scene;
use snapping::SnapLine;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use types::{Element, FileData};
use viewport::{Canvas, Viewport};

pub use keys::{bind_keys, bind_late_keys};

pub enum BoardEvent {
    Close,
    Changed,
    Toast(crate::design::ToastTone, String),
    OpenLink(String),
}

pub(crate) const FIT_OFFSETS: viewport::Offsets = viewport::Offsets { top: (chrome::style::TOP_PADDING + crate::design::toolbar::TOOLBAR_H) as f64 + 24., right: 24., bottom: 24., left: 24. };

pub struct Hooks<'a>(pub &'a dyn text_measure::Measure);
impl binding::BindingHooks for Hooks<'_> {
    fn handle_bind_text_resize(&self, arrow_id: &str, store: &mut dyn binding::BindingStore) {
        text::handle_bind_text_resize(store, arrow_id, self.0, None, false, false, false)
    }
}

pub(crate) fn lctx<'a>(app: &AppState, hooks: &'a Hooks<'a>, new: bool) -> linear::LinearCtx<'a> {
    linear::LinearCtx { hooks, ..linear::LinearCtx::from_app(app, new) }
}

pub struct BoardView {
    pub scene: Scene,
    pub files: BTreeMap<String, FileData>,
    pub app: AppState,
    pub height: f32,
    pub(crate) store: Store,
    pub(crate) history: History,
    pub(crate) m: Rc<GpuiMeasure>,
    pub(crate) painter: Rc<RefCell<render::Painter>>,
    pub(crate) focus: FocusHandle,
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) gesture: Option<canvas::Gesture>,
    pub(crate) space: bool,
    pub(crate) nudged: bool,
    fitted: bool,
    pub(crate) linear: Option<LinearElementEditor>,
    pub(crate) multi: Option<String>,
    pub(crate) suggested: Option<SuggestedBinding>,
    pub(crate) snap_lines: Vec<SnapLine>,
    pub(crate) origin_snap_offset: Option<[f64; 2]>,
    pub(crate) text: Option<text_editor::TextEditing>,
    pub(crate) text_tool_hover: Option<text_tool::TextToolHover>,
    pub(crate) frame_name: Option<frame_name::FrameNameEditing>,
    pub(crate) frame_labels: Vec<(String, Bounds<Pixels>)>,
    pub(crate) font_cache: Option<Vec<types::Element>>,
    pub(crate) font_previewing: bool,
    pub(crate) refocus: bool,
    pub(crate) hover_cursor: CursorStyle,
    pub(crate) pointer: Point<Pixels>,
    pub(crate) menu: Option<(Point<Pixels>, bool)>,
    pub(crate) help: bool,
    pub(crate) copied_styles: Vec<Element>,
    pub(crate) flowchart: FlowChartCreator,
    pub(crate) navigator: FlowChartNavigator,
    pub(crate) faded: FxHashMap<String, f32>,
    saved: u64,
    slider: bool,
    pub(crate) aabbs: RefCell<FxHashMap<String, (i64, i64, [f64; 4])>>,
    pub(crate) hits: RefCell<canvas::HitIndex>,
    pub(crate) content: RefCell<Option<((i64, usize), Option<[f64; 4]>)>>,
    pub(crate) scrolled_outside: bool,
    chrome: Option<Entity<chrome::ChromeView>>,
    font_hint: Option<Entity<font_hint::FontHint>>,
    pub(crate) chrome_quiet: Cell<bool>,
    pub(crate) cursor_hint: Option<chrome::hints::CursorHintShown>,
    pub(crate) cursor_hint_at: Option<web_time::Instant>,
    pub(crate) wrap: actions::WrapMemory,
    pub(crate) convert: Option<chrome::convert::Open>,
    pub(crate) links: links::Links,
    pub(crate) note_cards: note_card::NoteCardsUi,
    pub(crate) laser: laser::LaserTrails,
    pub(crate) laser_paths: Vec<Vec<[f64; 2]>>,
    pub(crate) eye_dropper: Option<eye_dropper::EyeDropper>,
    pub(crate) pressure: Option<f32>,
    pub(crate) search: Option<find::Search>,
    pub(crate) search_query: String,
    search_pending: Option<String>,
    pub(crate) palette: Option<chrome::palette::Palette>,
    pub(crate) palette_focus: Option<crate::design::DialogFocus>,
    pub(crate) library: Option<library::LibraryPanel>,
    pub(crate) charts: Option<chrome::charts::Charts>,
    pub(crate) charts_focus: Option<crate::design::DialogFocus>,
    pub(crate) mermaid: Option<chrome::mermaid::Mermaid>,
    pub(crate) mermaid_focus: Option<crate::design::DialogFocus>,
    pub(crate) export: Option<chrome::export::Export>,
    pub(crate) export_focus: Option<crate::design::DialogFocus>,
    pub(crate) loading: Option<restore::SceneData>,
    pub(crate) loading_focus: Option<crate::design::DialogFocus>,
    title: Option<SharedString>,
    pub(crate) read_only_locked: bool,
    pre_read_only_view_mode: Option<bool>,
    theme_sig: (bool, crate::settings::Lang, u32, &'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScopeStamp { content: i64, items: Option<Vec<(String, i64, i64)>> }

impl EventEmitter<BoardEvent> for BoardView {}
impl Focusable for BoardView {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() }
}

pub(crate) fn tool_type(t: Tool) -> ToolType {
    match t {
        Tool::Selection => ToolType::Selection, Tool::Lasso => ToolType::Lasso, Tool::Hand => ToolType::Hand, Tool::Rectangle => ToolType::Rectangle,
        Tool::Diamond => ToolType::Diamond, Tool::Ellipse => ToolType::Ellipse, Tool::Arrow => ToolType::Arrow, Tool::Line => ToolType::Line,
        Tool::FreeDraw => ToolType::FreeDraw, Tool::Text => ToolType::Text, Tool::Image => ToolType::Image, Tool::Eraser => ToolType::Eraser,
        Tool::Frame => ToolType::Frame, Tool::StickyNote => ToolType::StickyNote,
        Tool::Embeddable => ToolType::Embeddable, Tool::Autoshape => ToolType::Autoshape, Tool::Laser => ToolType::Laser, Tool::BucketFill => ToolType::BucketFill,
    }
}

pub(crate) fn tool_of(t: ToolType) -> Tool {
    match t {
        ToolType::Lasso => Tool::Lasso, ToolType::Hand => Tool::Hand, ToolType::Rectangle => Tool::Rectangle, ToolType::Diamond => Tool::Diamond,
        ToolType::Ellipse => Tool::Ellipse, ToolType::Arrow => Tool::Arrow, ToolType::Line => Tool::Line, ToolType::FreeDraw => Tool::FreeDraw,
        ToolType::Text => Tool::Text, ToolType::Image => Tool::Image, ToolType::Eraser => Tool::Eraser, ToolType::Frame | ToolType::MagicFrame => Tool::Frame,
        ToolType::StickyNote => Tool::StickyNote, ToolType::Embeddable => Tool::Embeddable, ToolType::Autoshape => Tool::Autoshape, ToolType::Laser => Tool::Laser, ToolType::BucketFill => Tool::BucketFill, _ => Tool::Selection,
    }
}

pub struct Kept { pub board: Arc<Board>, elements: Vec<Element>, files: BTreeMap<String, FileData>, history: History }

impl BoardView {
    pub fn new(board: Arc<Board>, kept: Option<Kept>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut app = AppState::default();
        app.apply_exported(&board.app);
        prefs::load(&mut app);
        if matches!(crate::settings::lang(), crate::settings::Lang::Zh | crate::settings::Lang::ZhTw | crate::settings::Lang::Ja | crate::settings::Lang::Ko) {
            crate::font_downloads::want(crate::font_downloads::XIAOLAI, crate::font_downloads::Mode::Fetch);
        }
        let kept = kept.filter(|k| *k.board == *board);
        let bd = Arc::unwrap_or_clone(board);
        let (elements, files, history) = match kept {
            Some(k) => (k.elements, k.files, k.history),
            None => (bd.elements, bd.files, History::new()),
        };
        let mut v = BoardView {
            scene: Scene::new(elements), files, app, height: bd.height, store: Store::new(), history,
            m: render::measure(window), painter: Rc::new(RefCell::new({ let mut p = render::Painter::default(); p.screen_frame_names = true; p })), focus: cx.focus_handle().tab_stop(true), bounds: Rc::default(), gesture: None, space: false, nudged: false, fitted: false,
            linear: None, multi: None, suggested: None, snap_lines: vec![], origin_snap_offset: None, text: None, text_tool_hover: None, frame_name: None, frame_labels: vec![], font_cache: None, font_previewing: false, refocus: false, hover_cursor: CursorStyle::Arrow, pointer: point(px(0.), px(0.)),
            menu: None, help: false, copied_styles: vec![], flowchart: FlowChartCreator::default(), navigator: FlowChartNavigator::default(),
            faded: FxHashMap::default(), saved: 0, slider: false, aabbs: RefCell::default(), hits: RefCell::default(), content: RefCell::default(), scrolled_outside: false, chrome: None, font_hint: None, chrome_quiet: Cell::new(false), cursor_hint: None, cursor_hint_at: None,
            wrap: Default::default(), convert: None, links: Default::default(), note_cards: Default::default(), laser: Default::default(), laser_paths: vec![], eye_dropper: None, pressure: None, search: None, search_query: String::new(), search_pending: None, palette: None, palette_focus: None, library: None, charts: None, charts_focus: None, mermaid: None, mermaid_focus: None,
            export: None, export_focus: None, loading: None, loading_focus: None, title: None, read_only_locked: false, pre_read_only_view_mode: None,
            theme_sig: (crate::theme::dark(), crate::settings::lang(), crate::theme::ui_font().to_bits(), crate::theme::ui_family()),
        };
        v.store.schedule_action(CaptureUpdateAction::Never);
        let _ = v.store.commit(Some(v.scene.elements_including_deleted()), Some(&v.app));
        v.saved = v.scene_version();
        cx.observe_global::<crate::font_downloads::Changed>(|me, cx| {
            if cx.global::<crate::font_downloads::Changed>().ok && cx.global::<crate::font_downloads::Changed>().id == crate::font_downloads::XIAOLAI { me.fonts_arrived(cx) }
        }).detach();
        cx.observe_global::<library::Library>(|me, cx| if me.library.is_some() { cx.notify() }).detach();
        v
    }

    fn fonts_arrived(&mut self, cx: &mut Context<Self>) {
        use fdl_core::board::text::{redraw_text_bounding_box, refresh_text_dimensions};
        let m = self.m.clone();
        let stale: Vec<Element> = self.scene.non_deleted_elements().filter(|e| e.text().is_some_and(|t| fonts::needs_xiaolai(&t.original_text, t.font_family))).filter(|e| {
            let t = e.text().unwrap();
            let container = e.container_id().and_then(|c| self.scene.get_element(c));
            refresh_text_dimensions(e, container, &self.scene, Some(&t.original_text), None, &*m)
                .is_some_and(|d| d.text != t.text || (d.width - e.width).abs() > 0.01 || (d.height - e.height).abs() > 0.01)
        }).cloned().collect();
        for e in &stale { redraw_text_bounding_box(&mut self.scene, e, e.container_id(), &*m); }
        self.painter.borrow_mut().clear();
        if stale.is_empty() { cx.notify(); } else { self.commit(Some(CaptureUpdateAction::Never), cx); }
    }

    pub fn busy(&self) -> bool { self.gesture.is_some() || self.text.is_some() || self.frame_name.is_some() || self.multi.is_some() || self.slider || self.note_cards.picker.is_some() || self.note_cards.drawer.as_ref().is_some_and(|d| d.dirty) }

    pub fn reload(&mut self, board: &Board, cx: &mut Context<Self>) {
        if *self.board() == (Board { height: self.height, ..board.clone() }) { return }
        let came: rustc_hash::FxHashSet<&str> = board.elements.iter().map(|e| e.id.as_str()).collect();
        let gone = self.scene.elements_including_deleted().iter().filter(|e| e.is_deleted && !came.contains(e.id.as_str())).cloned();
        let elements: Vec<Element> = board.elements.iter().cloned().chain(gone).collect();
        self.scene.replace_all_elements(elements);
        self.files.extend(board.files.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.app.apply_exported(&board.app);
        if self.read_only_locked { self.app.view_mode_enabled = true; }
        let here: rustc_hash::FxHashSet<String> = self.scene.non_deleted_elements().map(|e| e.id.clone()).collect();
        self.app.selected_element_ids.retain(|id| here.contains(id));
        if self.app.selected_element_ids.is_empty() { self.app.selected_group_ids.clear(); self.app.editing_group_id = None; }
        self.sync_linear();
        self.menu = None;
        self.aabbs.borrow_mut().clear();
        *self.hits.borrow_mut() = canvas::HitIndex::default();
        *self.content.borrow_mut() = None;
        self.painter.borrow_mut().clear();
        self.store.schedule_action(CaptureUpdateAction::Never);
        let _ = self.store.commit(Some(self.scene.elements_including_deleted()), Some(&self.app));
        self.saved = self.scene_version();
        note_card::follow_scene(self, cx);
        cx.notify();
    }

    pub fn tool(&self) -> Tool { tool_of(self.app.active_tool.ty) }
    pub fn tool_locked(&self) -> bool { self.app.active_tool.locked }
    pub fn app_state(&self) -> &AppState { &self.app }
    pub fn elements(&self) -> &[Element] { self.scene.elements_including_deleted() }
    pub fn selected_elements(&self) -> Vec<&Element> {
        let all = self.scene.elements_including_deleted();
        let mut idx: Vec<usize> = self.app.selected_element_ids.iter().filter_map(|id| self.scene.get_element_index(id)).filter(|&i| !all[i].is_deleted).collect();
        idx.sort_unstable();
        idx.into_iter().map(|i| &all[i]).collect()
    }
    pub fn selection_scope(&self) -> Option<Vec<Element>> {
        if self.app.selected_element_ids.len() > 256 { return None; }
        let all = self.scene.elements_including_deleted();
        let mut idx: Vec<usize> = vec![];
        for id in self.app.selected_element_ids.iter().chain(self.app.editing_text_element.iter()) {
            let Some(i) = self.scene.get_element_index(id) else { continue };
            idx.push(i);
            let e = &all[i];
            idx.extend(e.bound_text_id().into_iter().chain(e.container_id()).filter_map(|r| self.scene.get_element_index(r)));
        }
        idx.sort_unstable();
        idx.dedup();
        Some(idx.into_iter().map(|i| all[i].clone()).collect())
    }
    pub(crate) fn scope_stamp(&self) -> ScopeStamp {
        let items = self.selection_scope().map(|v| v.into_iter().map(|e| (e.id, e.version, e.version_nonce)).collect());
        ScopeStamp { content: self.scene.content_nonce(), items }
    }
    pub(crate) fn scope_unchanged(&self, stamp: &ScopeStamp) -> bool {
        stamp.content == self.scene.content_nonce() || stamp.items.as_ref().is_some_and(|v| v.iter().all(|(id, ver, n)| {
            self.scene.get_element(id).is_some_and(|e| (e.version, e.version_nonce) == (*ver, *n) || self.scene.translation(id).is_some_and(|t| t.from == (*ver, *n)))
        }))
    }
    pub fn can_undo(&self) -> bool { !self.history.is_undo_stack_empty() }
    pub fn can_redo(&self) -> bool { !self.history.is_redo_stack_empty() }
    pub fn context_menu(&self) -> Option<(Point<Pixels>, bool)> { self.menu }
    pub fn close_context_menu(&mut self, cx: &mut Context<Self>) { if self.menu.take().is_some() { cx.notify(); } }
    pub fn help_open(&self) -> bool { self.help }
    pub fn begin_slider(&mut self) { self.slider = true; }
    pub fn sliding(&self) -> bool { self.slider }
    pub fn end_slider(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.slider, false) { return; }
        self.store.schedule_capture();
        self.commit(None, cx);
    }
    pub fn set_help_open(&mut self, open: bool, cx: &mut Context<Self>) { if self.help != open { self.help = open; cx.notify(); } }

    pub fn set_tool(&mut self, t: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_tool(t, window, cx);
        self.focus(window, cx);
    }

    pub fn pick_tool(&mut self, t: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_pending(window, cx);
        let ty = tool_type(t);
        crate::crash::crumb("board.tool", ty.as_str());
        let toggle = matches!(ty, ToolType::Hand | ToolType::Eraser);
        let mut next = actions::update_active_tool(&self.app, ty);
        if toggle && self.app.active_tool.ty != ty { next.last_active_tool = Some(self.app.active_tool.ty); }
        if !toggle { next.last_active_tool = None; }
        if !matches!(ty, ToolType::Arrow | ToolType::Line) { self.suggested = None; }
        if !matches!(ty, ToolType::Selection | ToolType::Lasso) { self.set_linear(None); }
        self.snap_lines.clear();
        self.origin_snap_offset = None;
        self.app.frame_to_highlight = None;
        self.app.active_tool = next;
        if !matches!(ty, ToolType::Selection) {
            self.clear_selection();
            self.multi = None;
        }
        if ty == ToolType::FreeDraw { self.store.schedule_capture(); }
        self.commit(None, cx);
        if ty == ToolType::Image { tools::image::pick_images(self, window, cx); }
    }

    pub fn run(&mut self, a: BoardAction, window: &mut Window, cx: &mut Context<Self>) { run::run(self, a, window, cx) }

    pub fn focus(&self, window: &mut Window, cx: &mut App) { window.focus(&self.focus, cx); }

    pub fn viewport(&self) -> Viewport { self.app.viewport() }

    pub(crate) fn canvas(&self) -> Canvas {
        let b = self.bounds.get();
        Canvas { offset_left: f32::from(b.origin.x) as f64, offset_top: f32::from(b.origin.y) as f64, width: f32::from(b.size.width) as f64, height: f32::from(b.size.height) as f64 }
    }

    pub(crate) fn view(&self) -> render::View {
        let (v, b) = (self.viewport(), self.bounds.get());
        let z = v.zoom as f32;
        render::View { zoom: z, origin: point(b.origin.x + px(v.scroll_x as f32 * z), b.origin.y + px(v.scroll_y as f32 * z)) }
    }

    pub(crate) fn scene_point(&self, p: Point<Pixels>) -> [f64; 2] { self.view().to_scene(p) }

    pub(crate) fn set_viewport(&mut self, v: Viewport, cx: &mut Context<Self>) {
        if v != self.viewport() {
            self.app.set_viewport(v);
            if let Some(t) = &mut self.text { t.restyle = true; }
            cx.notify();
        }
    }

    pub(crate) fn sync_linear(&mut self) {
        match &self.app.selected_linear_element {
            None => self.linear = None,
            Some(s) => {
                if self.linear.as_ref().is_none_or(|l| l.element_id != s.element_id) {
                    self.linear = LinearElementEditor::new(&s.element_id, &mut self.scene, s.is_editing);
                }
                if let Some(l) = &mut self.linear { l.is_editing = s.is_editing; }
                if self.linear.is_none() { self.app.selected_linear_element = None; }
            }
        }
    }

    pub(crate) fn set_linear(&mut self, l: Option<LinearElementEditor>) {
        self.app.selected_linear_element = l.as_ref().map(|l| SelectedLinearElement { element_id: l.element_id.clone(), is_editing: l.is_editing });
        self.linear = l;
    }

    pub(crate) fn clear_selection(&mut self) {
        self.app.selected_element_ids.clear();
        self.app.selected_group_ids.clear();
        self.app.editing_group_id = None;
    }

    pub(crate) fn apply(&mut self, r: actions::ActionResult, cx: &mut Context<Self>) {
        if let Some(els) = r.elements { self.scene.replace_all_elements(els); }
        if let Some(a) = r.app_state {
            let vp = self.viewport();
            self.app = a;
            if self.viewport() != vp && let Some(t) = &mut self.text { t.restyle = true; }
        }
        self.sync_linear();
        self.commit(Some(r.capture_update), cx);
    }

    pub(crate) fn commit(&mut self, action: Option<CaptureUpdateAction>, cx: &mut Context<Self>) {
        if let Some(a) = action { self.store.schedule_action(a); }
        let incs = self.store.commit(Some(self.scene.elements_including_deleted()), Some(&self.app));
        self.history.record_increments(&incs);
        self.wrap.observe(&self.app.selected_element_ids);
        let v = self.scene_version();
        if v != self.saved {
            self.saved = v;
            cx.emit(BoardEvent::Changed);
        }
        links::follow_selection(self, cx);
        note_card::follow_scene(self, cx);
        cx.notify();
    }

    fn scene_version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let els = self.scene.elements_including_deleted();
        let n = els.iter().fold(els.len() as u64 ^ (self.files.len() as u64) << 40, |n, e| n.wrapping_mul(31).wrapping_add(e.version as u64 ^ (e.version_nonce as u64) << 1 ^ e.is_deleted as u64));
        let a = &self.app;
        let mut h = rustc_hash::FxHasher::default();
        (&a.view_background_color, a.grid_size.to_bits(), a.grid_step.to_bits(), a.grid_mode_enabled, &a.locked_multi_selections).hash(&mut h);
        n ^ h.finish().rotate_left(17)
    }

    pub fn keep(&self) -> Kept {
        Kept { board: self.board(), elements: self.scene.elements_including_deleted().to_vec(), files: self.files.clone(), history: self.history.clone() }
    }

    pub fn board(&self) -> Arc<Board> {
        let elements: Vec<Element> = self.scene.non_deleted_elements().cloned().collect();
        let used: rustc_hash::FxHashSet<&str> = elements.iter().filter_map(|e| e.image().and_then(|i| i.file_id.as_deref())).collect();
        let files = self.files.iter().filter(|(k, _)| used.contains(k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        Arc::new(Board { elements, files, app: self.app.for_export(), height: self.height })
    }

    pub(crate) fn finish_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_some() { text_editor::submit(self, false, window, cx); }
        if self.frame_name.is_some() { frame_name::end(self, cx); }
        if self.multi.is_some() { tools::linear::finalize(self, cx); }
        note_card::save_drawer(self, cx);
    }

    pub fn zoom_to_fit(&mut self, cx: &mut Context<Self>) {
        let r = actions::action_zoom_to_fit(self.scene.elements_including_deleted(), &self.app, self.canvas(), Some(FIT_OFFSETS), None);
        match r.app_state {
            Some(a) if self.scene.non_deleted_len() > 0 => self.set_viewport(a.viewport(), cx),
            _ => self.set_viewport(Viewport { scroll_x: self.canvas().width / 2., scroll_y: self.canvas().height / 2., zoom: 1. }, cx),
        }
    }

    pub fn zoom_in(&mut self, cx: &mut Context<Self>) { let v = viewport::zoom_in(self.viewport(), self.canvas(), None, None); self.set_viewport(v, cx); }
    pub fn zoom_out(&mut self, cx: &mut Context<Self>) { let v = viewport::zoom_out(self.viewport(), self.canvas(), None, None); self.set_viewport(v, cx); }
    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) { let v = viewport::reset_zoom(self.viewport(), self.canvas(), None, None); self.set_viewport(v, cx); }

    pub fn title(&self) -> SharedString {
        self.title.clone().unwrap_or_else(|| crate::settings::tr("画板", "Board").into())
    }

    pub fn set_title(&mut self, t: impl Into<SharedString>) {
        let t = t.into();
        self.title = (!t.trim().is_empty()).then_some(t);
    }

    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        apply_read_only_view_mode(&mut self.read_only_locked, &mut self.pre_read_only_view_mode, &mut self.app.view_mode_enabled, on);
        if on {
            text_editor::close(self, cx);
            note_card::close_picker(self, cx);
            note_card::save_drawer(self, cx);
            if let Some(d) = &self.note_cards.drawer {
                d.editor.update(cx, |e, cx| { e.read_only = true; cx.notify(); });
            }
            if self.frame_name.is_some() { frame_name::end(self, cx); }
            if self.multi.is_some() { tools::linear::finalize(self, cx); }
            tools::crop::finish(self, cx);
            self.menu = None;
            self.help = false;
            self.convert = None;
            self.gesture = None;
            self.eye_dropper = None;
            chrome::set_pop(None, cx);
            self.clear_selection();
            self.set_linear(None);
            self.app.active_locked_id = None;
            self.suggested = None;
            self.snap_lines.clear();
            if !matches!(self.app.active_tool.ty, ToolType::Selection | ToolType::Lasso | ToolType::Hand) {
                self.app.active_tool = actions::update_active_tool(&self.app, self.app.preferred_selection_tool.ty);
            }
            self.refocus = true;
        } else if let Some(d) = &self.note_cards.drawer {
            let ro = self.app.view_mode_enabled || d.target_read_only;
            d.editor.update(cx, |e, cx| { e.read_only = ro; cx.notify(); });
        }
        self.chrome_quiet.set(false);
        if let Some(c) = &self.chrome { c.update(cx, |_, cx| cx.notify()); }
        cx.notify();
    }

    pub fn refresh_chrome(&mut self, cx: &mut Context<Self>) {
        self.chrome_quiet.set(false);
        self.painter.borrow_mut().clear();
        if let Some(c) = &self.chrome { c.update(cx, |_, cx| cx.notify()); }
        cx.notify();
    }

    pub fn set_link_place(&mut self, place: links::PlaceFn) { self.links.place = Some(place); }

    pub fn go_to_element(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.fitted { links::go_to(self, id, cx); } else { self.links.pending = Some(id.to_string()); }
    }

    pub(crate) fn first_view(&mut self, cx: &mut Context<Self>) {
        self.fitted = true;
        note_card::refresh_card_previews(self, cx);
        match self.links.pending.take() {
            Some(id) if links::go_to(self, &id, cx) => {}
            _ => self.zoom_to_fit(cx),
        }
        if let Some(q) = self.search_pending.take() { find::find_on_open(self, &q, cx); }
    }

    pub fn find_on_open(&mut self, q: &str, cx: &mut Context<Self>) { find::find_on_open(self, q, cx) }

    pub fn flush_note_drawer(&mut self, cx: &mut Context<Self>) { note_card::save_drawer(self, cx); }

    pub fn has_unsaved_drawer(&self) -> bool {
        self.note_cards.drawer.as_ref().is_some_and(|d| d.dirty)
    }

    pub fn sync_drawer_lock(&mut self, cx: &mut Context<Self>) {
        note_card::sync_drawer_lock(self, cx);
    }

    pub fn close_locked_encrypted_drawer(&mut self, cx: &mut Context<Self>) {
        note_card::close_locked_encrypted_drawer(self, cx);
    }

    pub fn has_locked_encrypted_drawer(&self, store: &crate::shared_store::SharedStore) -> bool {
        self.note_cards
            .drawer
            .as_ref()
            .is_some_and(|d| d.persisted && store.is_encrypted(&d.doc_id) && !store.is_unlocked(&d.doc_id))
    }

    pub fn drawer_editor_for(&self, id: &str, store: &crate::shared_store::SharedStore) -> Option<Entity<crate::editor::view::Editor>> {
        self.note_cards
            .drawer
            .as_ref()
            .filter(|d| d.persisted && store.same_file(&d.doc_id, id))
            .map(|d| d.editor.clone())
    }

    pub fn open_find_in_drawer(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ed) = self.note_cards.drawer.as_ref().map(|d| d.editor.clone()) else { return false };
        ed.update(cx, |e, cx| e.open_find(replace, window, cx));
        true
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_pending(window, cx);
        note_card::close_drawer(self, cx);
        cx.emit(BoardEvent::Close);
    }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        text_editor::restyle(self, window, cx);
        tools::laser::tick(self, window, cx);
        find::follow_scene(self);
        let palette = chrome::palette::render(self, window, cx);
        let charts = chrome::charts::render(self, window, cx);
        let mermaid = chrome::mermaid::render(self, window, cx);
        let export = chrome::export::render(self, window, cx);
        let loading = chrome::export::render_confirm(self, window, cx);
        note_card::grab_picker(self, window, cx);
        let note_picker = note_card::picker_modal(self, window, cx);
        let note_drawer = note_card::drawer_panel(self, window, cx);
        let note_bar = note_card::card_toolbar(self, cx);
        let refocus = std::mem::take(&mut self.refocus) || window.focused(cx).is_none();
        if refocus && self.text.is_none() && self.frame_name.is_none() && self.note_cards.picker.is_none() && !note_card::is_drawer_focused(self, window, cx) { self.focus(window, cx); }
        let canvas_el = canvas::canvas_element(self, cx).into_any_element();
        let editor = text_editor::element(self, window, cx);
        let labels = frame_name::labels(self, window);
        let frame_name = frame_name::element(self, cx);
        let unlock = chrome::unlock::render(self, cx);
        let convert = chrome::convert::render(self, cx);
        let link_popup = links::popup(self, window, cx);
        let link_tip = links::hotspot(self);
        let link_dialog = links::dialog(self, window, cx);
        find::grab(self, window, cx);
        let search = find::panel(self, window, cx);
        library::grab(self, window, cx);
        let library = library::panel(self, window, cx);
        let me = cx.entity();
        let chrome = self.chrome.get_or_insert_with(|| cx.new(|cx| chrome::ChromeView::new(&me, cx))).clone();
        let sig = (crate::theme::dark(), crate::settings::lang(), crate::theme::ui_font().to_bits(), crate::theme::ui_family());
        if self.theme_sig != sig {
            self.theme_sig = sig;
            self.chrome_quiet.set(false);
            self.painter.borrow_mut().clear();
            chrome.update(cx, |_, cx| cx.notify());
        }
        let hint = self.font_hint.get_or_insert_with(|| cx.new(font_hint::FontHint::new)).clone();
        div()
            .id("board")
            .key_context(if self.app.view_mode_enabled { "Board ViewMode" } else { "Board" })
            .track_focus(&self.focus)
            .occlude()
            .relative()
            .size_full()
            .bg(render::color(color::color_or_black(&self.app.view_background_color), 1.))
            .font_family(crate::theme::ui_family())
            .cursor(canvas::cursor(self))
            .map(|d| keys::listeners(d, cx))
            .map(|d| canvas::listeners(d, cx))
            .child(canvas_el)
            .child(div().absolute().top_0().left_0().size_full().overflow_hidden().children(labels).children(frame_name).children(unlock).children(convert))
            .children(editor)
            .child(AnyView::from(chrome).cached(StyleRefinement::default().absolute().top_0().left_0().size_full()))
            .child(div().absolute().top_0().left_0().size_full().overflow_hidden().children(link_tip).children(link_popup).children(note_bar))
            .children(link_dialog)
            .children(search)
            .children(library)
            .children(note_drawer)
            .children(note_picker)
            .children(palette)
            .children(charts)
            .children(mermaid)
            .children(export)
            .children(loading)
            .children(chrome::hints::line(self))
            .children(chrome::hints::cursor(self))
            .child(hint)
            .children(canvas::capture_layer(self, cx))
            .children(eye_dropper::render(self, cx))
    }
}

fn apply_read_only_view_mode(locked: &mut bool, saved_view_mode: &mut Option<bool>, view_mode: &mut bool, on: bool) {
    if on {
        if !*locked {
            *saved_view_mode = Some(*view_mode);
        }
        *locked = true;
        *view_mode = true;
    } else if *locked {
        *locked = false;
        if let Some(prev) = saved_view_mode.take() {
            *view_mode = prev;
        }
    }
}

#[cfg(test)]
mod read_only_tests {
    use super::apply_read_only_view_mode;

    #[test]
    fn unlock_restores_prior_edit_and_manual_view_modes() {
        let (mut locked, mut saved, mut view) = (false, None, false);
        apply_read_only_view_mode(&mut locked, &mut saved, &mut view, true);
        assert!(locked && view && saved == Some(false));
        apply_read_only_view_mode(&mut locked, &mut saved, &mut view, true);
        assert!(locked && view && saved == Some(false));
        apply_read_only_view_mode(&mut locked, &mut saved, &mut view, false);
        assert!(!locked && !view && saved.is_none());

        view = true;
        apply_read_only_view_mode(&mut locked, &mut saved, &mut view, true);
        assert!(locked && view && saved == Some(true));
        apply_read_only_view_mode(&mut locked, &mut saved, &mut view, false);
        assert!(!locked && view && saved.is_none());
    }
}
