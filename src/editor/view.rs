use super::core::{self, Core, Pos, Selection, TITLE};
use super::keymap as k;
use super::menus::{self, SlashKind};
use super::text::{LayoutCache, hit_test, hit_test_clipped};
use crate::docxml;
use crate::input::{TextField, TextFieldEvent, clamp_range, from16, live_marked, to16};
use crate::model::*;
use crate::store::PageWidth;
use fdl_core::editor::json::{JsonFormat, JsonFormatError};
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

const BLINK_FOR: Duration = Duration::from_secs(10);

pub enum EditorEvent {
    Changed,
    FolderOps(std::path::PathBuf, Entity<crate::table::BaseState>, Vec<fdl_core::table::folder::Change>),
    FolderViews(std::path::PathBuf, String),
    OpenPath(std::path::PathBuf),
    Save,
    Search(String),
    Catalogue(bool),
    OpenDoc(String),
    OpenRelative(String),
    OpenFile(std::path::PathBuf),
    OpenDocAt(String, usize),
    HideRefs,
    Mode(bool),
    Info(crate::store::InfoRow),
    Duplicate,
    Leave,
    Dismiss,
    HistoryEscape,
    FocusEscape,
    LibraryChanged,
    NoteSaved(Box<crate::table::NoteSaved>),
    CloudPick(std::path::PathBuf, crate::cloud::Keep),
    OpenAiSettings,
    LockedEdit,
    ScrollSettled,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct SubPage {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Slash {
    pub block: BlockId,
    pub trigger: usize,
    pub start: usize,
    pub selected: usize,
    pub pick: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlockSub {
    Indent,
    Color,
    Add(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxKind {
    Selection,
    Caret,
    Title,
    ReadOnly { sel: bool },
    Cell { block: BlockId, row: usize, col: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtxSub {
    Insert,
    Turn,
    Align,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    Add { block: BlockId, selected: usize },
    Ctx { pos: Point<Pixels>, kind: CtxKind, sub: Option<CtxSub> },
    Block { block: BlockId, sub: Option<BlockSub> },
    TurnInto,
    OrderedNumber { block: BlockId, pos: Point<Pixels>, edit: bool, depth: usize },
    Align,
    Color,
    Annotate,
    MarkBar { block: BlockId, range: Range<usize> },
    Link { block: BlockId, range: Range<usize>, only_link: bool },
    TbMore,
    Lang { block: BlockId, selected: usize },
    CalloutColor { block: BlockId, section: usize },
    Emoji { target: super::emoji_picker::EmojiTarget, selected: usize },
    CellBg,
    Equation { block: BlockId, offset: usize },
    CoverEdit,
    CoverPick { upload: bool },
    Info,
    Button { block: BlockId, offset: usize },
    Reminder { block: BlockId, offset: usize },
    Prop { key: String },
    PropDate { key: String, month: (i64, u32) },
}

pub type BoundsMap = Rc<RefCell<HashMap<BlockId, Bounds<Pixels>>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollIntent { RevealCaret, PreserveViewport }

thread_local! {
    static SHARED_COPIED_FORMAT: RefCell<Option<core::CopiedFormat>> = const { RefCell::new(None) };
}

fn store_shared_format(fmt: core::CopiedFormat) {
    SHARED_COPIED_FORMAT.with(|slot| *slot.borrow_mut() = Some(fmt));
}

fn load_shared_format() -> Option<core::CopiedFormat> {
    SHARED_COPIED_FORMAT.with(|slot| slot.borrow().clone())
}

pub(super) fn pick_loc(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FormatPainter {
    pub format: core::CopiedFormat,
    pub sticky: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ColumnDrag {
    pub anchor_pos: Pos,
    pub anchor_x: Pixels,
    pub anchor_y: Pixels,
}

#[derive(Clone, Copy)]
pub(super) struct Marquee {
    pub from: Point<Pixels>,
    pub scroll: Pixels,
    pub anchor: BlockId,
    pub on: bool,
    pub at: Point<Pixels>,
}

pub struct Editor {
    pub core: Core,
    pub focus: FocusHandle,
    pub cache: LayoutCache,
    pub block_bounds: BoundsMap,
    pub grids_across: std::cell::RefCell<std::collections::HashSet<BlockId>>,
    pub list: ListState,
    pub(super) items: Vec<super::render::Item>,
    pub(super) item_keys: Vec<u64>,
    pub(super) item_base_keys: Vec<u64>,
    pub(super) item_tops: Vec<BlockId>,
    pub(super) items_key: Option<u64>,
    pub(super) item_by_block: rustc_hash::FxHashMap<BlockId, usize>,
    pub(super) items_synced: Option<super::render::ItemsSync>,
    pub(super) ai_rewrite: Entity<crate::ai_rewrite::AiRewritePopover>,
    pub(super) format_painter: Option<FormatPainter>,
    pub(super) copied_format: Option<core::CopiedFormat>,
    pub(super) col_sel_drag: Option<ColumnDrag>,
    pub(super) reveal: Option<(super::render::Reveal, u8)>,
    pub(super) frame: super::render::Frame,
    pub(super) code_rows: HashMap<BlockId, Vec<usize>>,
    pub slash_scroll: ScrollHandle,
    pub slash_cols: std::cell::Cell<usize>,
    pub slash_bar: std::rc::Rc<crate::design::ScrollBar>,
    pub code_hscroll: RefCell<HashMap<BlockId, (ScrollHandle, Rc<super::scrollbar::Scrollbar>)>>,
    pub mention_scroll: ScrollHandle,
    pub links: super::links::Links,
    pub mention: Option<super::links::Mention>,
    pub content_origin: Rc<Cell<Point<Pixels>>>,
    pub probes: RefCell<Vec<(super::overlays::Probe, Option<Bounds<Pixels>>)>>,
    pub marked: Option<(BlockId, Range<usize>)>,
    pub dragging: bool,
    pub(super) marquee: Option<Marquee>,
    drag_at: Option<Point<Pixels>>,
    drag_scrolled: Option<web_time::Instant>,
    drag_hscroll_pending: bool,
    drag_active: Option<bool>,
    pub gap_press: Option<Point<Pixels>>,
    pub hover: Option<BlockId>,
    pub hover_clipped: bool,
    pub typing: bool,
    pub handle_targets: Vec<BlockId>,
    pub caret_visible: bool,
    blink: Option<Task<()>>,
    pub goal_x: Option<Pixels>,
    goal_x_local: Option<(BlockId, Pixels)>,
    pub(super) caret_row_end: Option<(BlockId, usize)>,
    pub slash: Option<Slash>,
    pub menu: Option<Menu>,
    pub toolbar_hidden: bool,
    pub focus_mode: bool,
    pub pointer_hidden: bool,
    pub autoscroll: bool,
    pub(super) caret_glide: super::caret_glide::CaretGlide,
    pub(super) glide: Option<(web_time::Instant, Pixels, u8)>,
    pub(super) below_h: f32,
    pub(super) zoom_badge: Option<(u32, web_time::Instant)>,
    pub(super) zoom_acc: f32,
    pub(super) lit: Option<(usize, usize)>,
    pub(super) lit_fade: Option<((usize, usize), web_time::Instant)>,
    pub(super) tw_centred: bool,
    pub(super) tw_size: Option<Size<Pixels>>,
    pub(super) tw_snap: bool,
    pub(super) custom_pick: Option<(bool, Option<BlockId>)>,
    pub(super) color_field: Entity<TextField>,
    pub last_lang: String,
    explicit_code_lang: rustc_hash::FxHashSet<BlockId>,
    pub(super) md_preview_hold: Option<BlockId>,
    pub link_field: Entity<TextField>,
    pub link_text_field: Entity<TextField>,
    pub(super) link_ui: super::link::LinkUi,
    pub eq_field: Entity<TextField>,
    pub number_field: Entity<TextField>,
    pub lang_field: Entity<TextField>,
    pub emoji_field: Entity<TextField>,
    pub emoji_scroll: ScrollHandle,
    pub emoji_bar: std::rc::Rc<crate::design::ScrollBar>,
    pub emoji_search_active: bool,
    pub(super) cover_ui: super::cover::CoverUi,
    pub(super) props_ui: super::props::PropsUi,
    pub find: Option<super::find::Find>,
    pub find_field: Entity<TextField>,
    pub cm: super::comments::CommentUi,
    pub replace_field: Entity<TextField>,
    pub page_width: Option<PageWidth>,
    pub(super) layout: super::catalogue::PageLayout,
    pub cat_pinned: bool,
    pub cat_float: bool,
    pub sub_pages: Vec<SubPage>,
    pub(super) cat_entries: Rc<Vec<super::catalogue::CatEntry>>,
    pub(super) tocs: (Option<(u64, u64)>, Vec<BlockId>),
    pub(super) cat_generation: Option<(u64, u64, crate::settings::Lang)>,
    pub(super) cat_doc_gen: Option<u64>,
    pub(super) cat_text_w: fdl_core::editor::perf_trail::OutlineWidthCache,
    pub(super) cat_icon: Option<String>,
    pub(super) cat_has_rich: bool,
    pub(super) cat_width: (Option<(u64, u64, &'static str, u32)>, f32),
    pub(super) board_theme_dirty: bool,
    last_comment_on_demand: bool,
    last_remote_images: bool,
    pub(super) cat_hover: Option<BlockId>,
    pub(super) cat_drag: Option<super::catalogue::CatDrag>,
    pub(super) cat_rows: Vec<(BlockId, usize)>,
    pub(super) cat_list_top: Rc<Cell<Pixels>>,
    pub(super) cat_rect: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) cat_pin_rect: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) cat_collapsed: std::collections::HashSet<BlockId>,
    pub(super) cat_active: Option<BlockId>,
    pub(super) cat_shown_active: Option<BlockId>,
    pub(super) cat_seen: ((usize, u32), BlockId),
    pub(super) cat_jump: Option<BlockId>,
    pub(super) cat_scroll: UniformListScrollHandle,
    pub(super) cat_bar: Rc<crate::design::ScrollBar>,
    pub(super) scrollbar: Rc<super::scrollbar::Scrollbar>,
    pub(super) gap_hover: Option<(BlockId, usize, bool)>,
    pub(super) col_drag: Option<super::grid::ColDrag>,
    pub(super) block_drag: Option<super::drag::BlockDrag>,
    pub(super) drag_fx: RefCell<super::drag::DragFx>,
    pub(super) rendered_top: Cell<Option<(usize, usize)>>,
    pub(super) drop_flash: Option<(Vec<BlockId>, web_time::Instant)>,
    pub(super) fold_anim: Option<(BlockId, web_time::Instant)>,
    pub(super) zoom_anim: Option<super::render::ZoomAnim>,
    pub(super) col_anim: HashMap<BlockId, (Vec<f32>, web_time::Instant)>,
    pub(super) tables: super::table::TableUi,
    pub(super) captions: HashMap<BlockId, (Entity<TextField>, Vec<Subscription>)>,
    pub(super) caption_editing: Option<BlockId>,
    pub(super) lang_btns: Rc<RefCell<HashMap<BlockId, Bounds<Pixels>>>>,
    pub(super) img: super::image::ImageUi,
    pub(super) cd: super::countdown::CdUi,
    pub(super) boards: super::board::BoardUi,
    pub(super) datatables: super::datatable::DataTablesUi,
    pub(super) embeds: super::embed::EmbedUi,
    pub table_file: bool,
    pub html_file: Option<std::path::PathBuf>,
    pub(super) btn: super::button::BtnUi,
    pub(super) rm: super::reminder::RmUi,
    pub(super) file: super::file::FileUi,
    pub(super) heading_orders: rustc_hash::FxHashMap<BlockId, String>,
    pub(super) heading_orders_gen: Option<u64>,
    pub(super) size_pick: (usize, usize),
    pub modified: u64,
    pub created: u64,
    pub read_only: bool,
    pub locked: bool,
    pub embedded: bool,
    pub(super) embed_scroll_y: Rc<Cell<f32>>,
    pub markdown: bool,
    pub board_file: bool,
    pub doc_id: String,
    pub doc_dir: Option<std::path::PathBuf>,
    pub tight_blocks: rustc_hash::FxHashSet<BlockId>,
    pub(super) ro_doc: Option<crate::model::Document>,
    pub preview: bool,
    pub history_drawer: bool,
    pub diff_marks: Option<std::collections::HashMap<BlockId, fdl_core::changes::Change>>,
    pub diff_focus: Option<BlockId>,
    pub cloud_bars: Vec<crate::cloud::ui::conflict::Bar>,
    pub cloud_open: std::collections::HashSet<usize>,
    pub(super) cloud_place: CloudPlace,
    pub info: crate::store::InfoRow,
    pub(super) info_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub restore_top: Option<(usize, f32)>,
    pub loading_more: bool,
    pub(super) user_scrolled: Rc<Cell<bool>>,
    scroll_seen: Option<(usize, u32)>,
    scroll_settle_task: Option<Task<()>>,
    pub(super) vim: fdl_core::editor::vim::VimState,
    pub(super) spell: super::proof::SpellState,
    pub(super) which_key: (bool, Option<Task<()>>, bool),
    _subs: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for Editor {}

#[derive(Default)]
pub struct CloudPlace { pub key: Option<(u64, u64)>, pub at: rustc_hash::FxHashMap<BlockId, Vec<(usize, bool)>>, pub head: Vec<usize>, pub bars: u64, pub stale: rustc_hash::FxHashSet<usize> }

impl Editor {
    pub fn set_cloud_bars(&mut self, bars: Vec<crate::cloud::ui::conflict::Bar>, cx: &mut Context<Self>) {
        if bars == self.cloud_bars { return }
        self.cloud_bars = bars;
        self.cloud_open.clear();
        self.cloud_place.bars = self.cloud_place.bars.wrapping_add(1);
        cx.notify();
    }

    pub fn reveal_first_cloud_bar(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.cloud_bars.first() else { return };
        self.restore_top = None;
        match crate::cloud::ui::conflict::locate(&self.core.doc, &b.place).filter(|_| crate::cloud::ui::conflict::found(&self.core.doc, &b.place)) {
            Some((id, _)) => self.scroll_to_block(id, cx),
            None => { self.reveal = None; self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) }); cx.notify() }
        }
    }

    pub(super) fn place_cloud_bars(&mut self) -> u64 {
        let open: u64 = self.cloud_open.iter().map(|i| 1u64 << (i % 64)).fold(0, |a, b| a ^ b);
        let key = (self.core.generation, self.cloud_place.bars);
        if self.cloud_place.key != Some(key) {
            self.cloud_place.key = Some(key);
            self.cloud_place.at.clear();
            self.cloud_place.head.clear();
            self.cloud_place.stale.clear();
            for (i, b) in self.cloud_bars.iter().enumerate() {
                if !crate::cloud::ui::conflict::found(&self.core.doc, &b.place) { self.cloud_place.stale.insert(i); self.cloud_place.head.push(i); continue }
                match crate::cloud::ui::conflict::locate(&self.core.doc, &b.place) {
                    Some((id, after)) => self.cloud_place.at.entry(id).or_default().push((i, after)),
                    None => self.cloud_place.head.push(i),
                }
            }
        }
        if self.cloud_bars.is_empty() { 0 } else { self.cloud_place.bars.wrapping_mul(31) ^ open.wrapping_mul(0x9E37_79B9) ^ 1 }
    }

    pub(super) fn cloud_bars_el(&self, id: Option<BlockId>, after: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.cloud_bars.is_empty() || self.preview { return None }
        let list: Vec<usize> = match id {
            Some(id) => self.cloud_place.at.get(&id)?.iter().filter(|(_, a)| *a == after).map(|(i, _)| *i).collect(),
            None => self.cloud_place.head.clone(),
        };
        if list.is_empty() { return None }
        let can_edit = true;
        let mut col = div().w_full().flex().flex_col();
        for i in list {
            let bar = &crate::cloud::ui::conflict::Bar { stale: self.cloud_place.stale.contains(&i), ..self.cloud_bars[i].clone() };
            let record = bar.record.clone();
            let pick = cx.listener(move |_: &mut Editor, keep: &crate::cloud::Keep, _, cx| cx.emit(EditorEvent::CloudPick(record.clone(), *keep)));
            let fold = cx.listener(move |e: &mut Editor, _: &(), _, cx| { if !e.cloud_open.remove(&i) { e.cloud_open.insert(i); } cx.notify(); });
            col = col.child(crate::cloud::ui::conflict::bar_el(format!("cloud-bar-{}-{i}", cx.entity_id()), bar, self.cloud_open.contains(&i), can_edit,
                move |keep, window, cx| pick(&keep, window, cx), move |window, cx| fold(&(), window, cx)));
        }
        Some(col.into_any_element())
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn looks_like_url(q: &str) -> bool {
    q.contains("://") || q.starts_with("www.") || (q.contains('@') && q.contains('.'))
}

impl Editor {
    pub fn new(doc: Document, modified: u64, page_width: Option<PageWidth>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let color_field = cx.new(|cx| TextField::new("#3370FF", cx));
        let link_field = cx.new(|cx| {
            let mut f = TextField::new("粘贴或输入链接", cx);
            f.tab_events = true;
            f
        });
        let link_text_field = cx.new(|cx| {
            let mut f = TextField::new("输入文本", cx);
            f.tab_events = true;
            f
        });
        let lang_field = cx.new(|cx| TextField::new("搜索", cx));
        let emoji_field = cx.new(|cx| {
            let mut f = TextField::new("搜索", cx);
            f.size = 16.;
            f.line_height = 24.;
            f
        });
        let find_field = cx.new(|cx| TextField::new("在文档内查找", cx));
        let replace_field = cx.new(|cx| TextField::new("请输入文字", cx));
        let number_field = cx.new(|cx| TextField::new("编号", cx));
        let eq_field = cx.new(|cx| {
            let mut f = TextField::new("请输入公式", cx);
            f.multiline = true;
            f.wrap = true;
            f.mono = true;
            f.max_len = Some(10000);
            f
        });
        let ai_rewrite = cx.new(crate::ai_rewrite::AiRewritePopover::new);
        super::text::sync_emoji_style();
        let focus = cx.focus_handle().tab_stop(true);
        let mut subs = vec![
            cx.subscribe_in(&ai_rewrite, window, |this, _, ev: &crate::ai_rewrite::AiRewriteEvent, window, cx| {
                if matches!(
                    ev,
                    crate::ai_rewrite::AiRewriteEvent::Accept { .. }
                        | crate::ai_rewrite::AiRewriteEvent::InsertBelow { .. }
                ) {
                    if this.read_only {
                        this.read_only_toast(cx);
                        return;
                    }
                    this.core.clear_extra_cursors();
                }
                if crate::ai_rewrite::apply_event_to_core(&mut this.core, ev) {
                    this.changed(window, cx);
                }
                match ev {
                    crate::ai_rewrite::AiRewriteEvent::Accept { .. }
                    | crate::ai_rewrite::AiRewriteEvent::InsertBelow { .. }
                    | crate::ai_rewrite::AiRewriteEvent::Closed => {
                        window.focus(&this.focus, cx);
                        this.restart_blink(window, cx);
                        cx.notify();
                    }
                    crate::ai_rewrite::AiRewriteEvent::OpenSettings => {
                        cx.emit(EditorEvent::OpenAiSettings);
                        this.toast_kind(
                            crate::editor_ui::ToastKind::Info,
                            pick_loc("Configure an AI provider in Settings", "请在设置中配置 AI 服务商"),
                            cx,
                        );
                        cx.notify();
                    }
                    crate::ai_rewrite::AiRewriteEvent::Copied => {
                        this.toast_kind(
                            crate::editor_ui::ToastKind::Success,
                            pick_loc("Copied AI rewrite", "已复制 AI 改写结果"),
                            cx,
                        );
                        cx.notify();
                    }
                }
            }),
            cx.on_focus(&focus, window, |e, window, cx| e.restart_blink(window, cx)),
            cx.observe_window_activation(window, |e, window, cx| { e.restart_blink(window, cx); cx.notify(); }),
            cx.subscribe_in(&number_field, window, |this, _, ev: &TextFieldEvent, window, cx| {
                if !matches!(this.menu, Some(Menu::OrderedNumber { edit: true, .. })) { return }
                match ev {
                    TextFieldEvent::Submit => this.submit_ordered_number(window, cx),
                    TextFieldEvent::Cancel => this.close_menu_focus(window, cx),
                    _ => cx.notify(),
                }
            }),
            cx.subscribe_in(&find_field, window, |this, _, ev: &TextFieldEvent, window, cx| this.on_find_event(ev, window, cx)),
            cx.subscribe_in(&replace_field, window, |this, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Cancel => this.close_find(window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&color_field, window, |this, field, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => {
                    let text = field.read(cx).text.clone();
                    this.submit_custom_color(&text, window, cx);
                }
                TextFieldEvent::Cancel => { this.custom_pick = None; window.focus(&this.focus, cx); cx.notify() }
                _ => cx.notify(),
            }),
            cx.subscribe_in(&link_field, window, |this, _, ev: &TextFieldEvent, window, cx| this.on_link_field(ev, false, window, cx)),
            cx.subscribe_in(&link_text_field, window, |this, _, ev: &TextFieldEvent, window, cx| this.on_link_field(ev, true, window, cx)),
            cx.subscribe_in(&eq_field, window, |this, field, ev: &TextFieldEvent, window, cx| {
                let Some(Menu::Equation { block, offset }) = this.menu.clone() else { return };
                match ev {
                    TextFieldEvent::Changed => {
                        let (src, at_end) = { let f = field.read(cx); (f.text.clone(), f.caret() == f.text.len()) };
                        this.core.set_equation_source(Pos::new(block, offset), &src);
                        if at_end { crate::design::scroll::handle("equation-input").scroll_to_bottom(); }
                        this.changed(window, cx);
                    }
                    TextFieldEvent::Cancel | TextFieldEvent::RightEdge => this.close_equation_editor(true, window, cx),
                    TextFieldEvent::LeftEdge => this.close_equation_editor(false, window, cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&emoji_field, window, |this, _, ev: &TextFieldEvent, window, cx| this.on_emoji_field(ev, window, cx)),
            cx.subscribe_in(&lang_field, window, |this, _, ev: &TextFieldEvent, window, cx| {
                let Some(Menu::Lang { block, selected }) = this.menu.clone() else { return };
                let n = menus::filter_languages(&this.lang_field.read(cx).query()).len();
                match ev {
                    TextFieldEvent::Changed => this.menu = Some(Menu::Lang { block, selected: 0 }),
                    TextFieldEvent::Up if n > 0 => {
                        this.menu = Some(Menu::Lang { block, selected: (selected + n - 1) % n })
                    }
                    TextFieldEvent::Down if n > 0 => this.menu = Some(Menu::Lang { block, selected: (selected + 1) % n }),
                    TextFieldEvent::Submit => {
                        if let Some(l) = menus::filter_languages(&this.lang_field.read(cx).query()).get(selected) {
                            this.set_lang(block, l, window, cx);
                        }
                        return;
                    }
                    TextFieldEvent::Cancel => return this.close_menu_focus(window, cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        let (cd, cd_subs) = super::countdown::CdUi::new(window, cx);
        subs.extend(cd_subs);
        let (btn, btn_subs) = super::button::BtnUi::new(window, cx);
        subs.extend(btn_subs);
        let (rm, rm_subs) = super::reminder::RmUi::new(window, cx);
        subs.extend(rm_subs);
        let (cm, cm_subs) = super::comments::CommentUi::new(window, cx);
        subs.extend(cm_subs);
        let user_scrolled = Rc::new(Cell::new(false));
        let list = ListState::new(0, ListAlignment::Top, px(super::scrollbar::OVERDRAW));
        let scrolled_flag = user_scrolled.clone();
        list.set_scroll_handler(move |_, _, _| scrolled_flag.set(true));
        let mut e = Editor {
            core: Core::new(doc),
            focus: focus.clone(),
            cache: Default::default(),
            block_bounds: Default::default(),
            caret_glide: Default::default(),
            grids_across: Default::default(),
            list,
            items: vec![],
            item_keys: vec![],
            item_base_keys: vec![],
            item_tops: vec![],
            items_key: None,
            item_by_block: Default::default(),
            items_synced: None,
            ai_rewrite,
            format_painter: None,
            copied_format: None,
            col_sel_drag: None,
            reveal: None,
            frame: Default::default(),
            code_rows: HashMap::new(),
            slash_scroll: ScrollHandle::new(),
            slash_cols: Default::default(),
            slash_bar: std::rc::Rc::new(crate::design::ScrollBar::rounded(crate::design::geo().menu_r)),
            code_hscroll: Default::default(),
            mention_scroll: ScrollHandle::new(),
            links: Default::default(),
            mention: None,
            content_origin: Rc::new(Cell::new(Point::default())),
            probes: RefCell::new(vec![]),
            marked: None,
            dragging: false,
            marquee: None,
            drag_at: None,
            drag_scrolled: None,
            drag_hscroll_pending: false,
            drag_active: None,
            gap_press: None,
            hover: None,
            hover_clipped: false,
            typing: false,
            handle_targets: vec![],
            caret_visible: true,
            blink: None,
            goal_x: None,
            goal_x_local: None,
            caret_row_end: None,
            slash: None,
            menu: None,
            toolbar_hidden: false,
            focus_mode: false,
            pointer_hidden: false,
            autoscroll: false,
            glide: None,
            below_h: 200.,
            zoom_badge: None,
            zoom_acc: 0.,
            lit: None,
            lit_fade: None,
            tw_centred: false,
            tw_size: None,
            tw_snap: false,
            custom_pick: None,
            color_field,
            last_lang: crate::settings::last_code_lang(),
            explicit_code_lang: Default::default(),
            md_preview_hold: None,
            link_field,
            link_text_field,
            link_ui: Default::default(),
            eq_field,
            number_field,
            lang_field,
            emoji_field,
            emoji_scroll: ScrollHandle::new(),
            emoji_bar: std::rc::Rc::new(crate::design::ScrollBar::rounded(0.)),
            emoji_search_active: false,
            cover_ui: super::cover::CoverUi::new(),
            props_ui: Default::default(),
            find: None,
            find_field,
            replace_field,
            page_width,
            layout: Default::default(),
            cat_pinned: false,
            cat_float: false,
            sub_pages: vec![],
            cat_entries: Rc::default(),
            tocs: Default::default(),
            cat_generation: None,
            cat_doc_gen: None,
            cat_text_w: Default::default(),
            cat_icon: None,
            cat_has_rich: false,
            cat_width: (None, 0.),
            board_theme_dirty: false,
            last_comment_on_demand: super::comments::on_demand(),
            last_remote_images: crate::settings::prefs().remote_images,
            cat_hover: None,
            cat_drag: None,
            cat_rows: vec![],
            cat_list_top: Rc::default(),
            cat_rect: Rc::default(),
            cat_pin_rect: Rc::default(),
            cat_collapsed: Default::default(),
            cat_active: None,
            cat_shown_active: None,
            cat_seen: ((usize::MAX, 0), TITLE),
            cat_jump: None,
            cat_scroll: UniformListScrollHandle::new(),
            cat_bar: Default::default(),
            scrollbar: Rc::default(),
            gap_hover: None,
            col_drag: None,
            block_drag: None,
            drag_fx: Default::default(),
            rendered_top: Cell::new(None),
            drop_flash: None,
            fold_anim: None,
            zoom_anim: None,
            col_anim: HashMap::default(),
            tables: Default::default(),
            captions: HashMap::new(),
            caption_editing: None,
            lang_btns: Rc::default(),
            img: super::image::ImageUi::new(window.window_handle(), cx),
            file: super::file::FileUi::new(),
            heading_orders: Default::default(),
            heading_orders_gen: None,
            size_pick: (0, 0),
            modified,
            created: modified,
            read_only: false,
            locked: false,
            embedded: false,
            embed_scroll_y: Rc::new(Cell::new(0.)),
            markdown: false,
            board_file: false,
            doc_id: String::new(),
            doc_dir: None,
            tight_blocks: Default::default(),
            ro_doc: None,
            preview: false,
            history_drawer: false,
            diff_marks: None,
            diff_focus: None,
            cloud_bars: vec![],
            cloud_open: Default::default(),
            cloud_place: Default::default(),
            info: Default::default(),
            info_bounds: Default::default(),
            restore_top: None,
            loading_more: false,
            user_scrolled,
            scroll_seen: None,
            scroll_settle_task: None,
            cd,
            boards: Default::default(),
            datatables: Default::default(),
            embeds: Default::default(),
            table_file: false,
            html_file: None,
            btn,
            rm,
            cm,
            vim: Default::default(),
            spell: Default::default(),
            which_key: (false, None, false),
            _subs: subs,
        };
        e.cat_seen.1 = e.core.sel.head.block;
        cx.on_release(|e: &mut Self, cx| e.release_lightbox_images(cx)).detach();
        e.restart_blink(window, cx);
        e
    }

    pub fn set_restore_top(&mut self, top: Option<(usize, f32)>) {
        self.restore_top = top;
        self.user_scrolled.set(false);
    }

    pub(super) fn cancel_pending_restore_if_scrolled(&mut self) {
        if self.user_scrolled.get() {
            self.restore_top = None;
        }
    }

    pub fn scroll_top(&self) -> Option<(usize, f32)> {
        if !self.user_scrolled.get()
            && let Some((ix, y)) = self.restore_top
        {
            let y = if y.is_finite() { y.max(0.) } else { 0. };
            return (ix > 0 || y > 0.).then_some((ix, y));
        }
        let count = self.list.item_count();
        if count == 0 {
            return None;
        }
        let top = self.list.logical_scroll_top();
        if top.item_ix >= count {
            return None;
        }
        let y = f32::from(top.offset_in_item);
        let y = if y.is_finite() { y.max(0.) } else { 0. };
        (top.item_ix > 0 || y > 0.).then_some((top.item_ix, y))
    }

    pub(super) fn note_scroll_changed(&mut self, cx: &mut Context<Self>) {
        self.cancel_pending_restore_if_scrolled();
        if self.embedded || self.preview || self.board_file || self.table_file || self.restore_top.is_some() {
            return;
        }
        let cur = self.scroll_top().map_or((0, 0), |(ix, y)| (ix, y.to_bits()));
        let was = self.scroll_seen.replace(cur);
        if was.is_none() || was == Some(cur) {
            return;
        }
        self.scroll_settle_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
            let _ = this.update(cx, |e, cx| {
                e.scroll_settle_task = None;
                cx.emit(EditorEvent::ScrollSettled);
            });
        }));
    }

    pub fn caret_place(&self) -> Option<[u32; 4]> {
        if self.board_file || self.table_file { return None }
        let units = self.core.units();
        let ix = |b| units.iter().position(|u| u.id == b).map(|i| i as u32);
        let s = self.core.sel;
        Some([ix(s.anchor.block)?, s.anchor.offset as u32, ix(s.head.block)?, s.head.offset as u32])
    }

    pub fn put_caret(&mut self, at: [u32; 4]) {
        if self.board_file || self.table_file { return }
        let units = self.core.units();
        let pos = |u: u32, off: u32| -> Option<(Pos, Option<BlockId>)> {
            let u = units.get(u as usize)?;
            if self.core.is_hidden(u.id) { return None }
            let off = match self.core.text_of(u.id) {
                Some(t) if u.text => { let mut o = (off as usize).min(t.text.len()); while !t.text.is_char_boundary(o) { o -= 1 } o }
                _ => 0,
            };
            Some((Pos::new(u.id, off), u.scope))
        };
        let (Some((anchor, a)), Some((head, h))) = (pos(at[0], at[1]), pos(at[2], at[3])) else { return };
        self.core.set_single_sel(if a == h { Selection { anchor, head } } else { Selection::caret(head) });
    }

    pub fn restart_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.caret_visible = true;
        if std::env::var_os("FDL_NOBLINK").is_some() {
            self.blink = None;
            return;
        }
        if !self.blinks(window) {
            self.blink = None;
            return;
        }
        let since = web_time::Instant::now();
        self.blink = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let go_on = this.update_in(cx, |e, window, cx| {
                    let on = e.blinks(window) && since.elapsed() < BLINK_FOR;
                    e.caret_visible = !e.caret_visible || !on;
                    cx.notify();
                    on
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn blinks(&self, window: &Window) -> bool { window.is_window_active() && self.focus.is_focused(window) }

    pub fn receive_markdown(&mut self, next: &Core, cx: &mut Context<Self>) {
        let old_units = self.core.units();
        let new_units = next.units();
        let remap = |pos: Pos| {
            if pos.block == TITLE { return pos }
            let ix = old_units.iter().position(|u| u.id == pos.block).unwrap_or(0);
            let text = self.core.text_of(pos.block);
            let block = text.and_then(|t| new_units.iter().enumerate()
                .filter(|(_, u)| u.id != TITLE && next.text_of(u.id).is_some_and(|v| v.text == t.text))
                .min_by_key(|(j, _)| j.abs_diff(ix)).map(|(_, u)| u))
                .or_else(|| new_units.get(ix)).or_else(|| new_units.last());
            Pos::new(block.map_or(TITLE, |u| u.id), pos.offset)
        };
        let head = remap(self.core.sel.head);
        let anchor = if self.core.sel.is_collapsed() { head } else { remap(self.core.sel.anchor) };
        let scope = |p: Pos| new_units.iter().find(|u| u.id == p.block).and_then(|u| u.scope);
        self.core.set_single_sel(if scope(anchor) == scope(head) { Selection { anchor, head } } else { Selection::caret(head) });
        let top = self.scroll_top();
        self.set_restore_top(top);
        self.receive_document(next, cx);
    }

    pub fn receive_external(&mut self, next: &crate::model::Document, cx: &mut Context<Self>) {
        let mut core = self.core.clone();
        core.take_revision(next.clone());
        let sel = core.sel;
        let top = self.scroll_top();
        self.set_restore_top(top);
        self.receive_document(&core, cx);
        self.core.sel = sel;
        self.core.fix_selection();
    }

    pub(super) fn marked_range(&self) -> Option<(BlockId, Range<usize>)> {
        self.core.composition_range()
    }

    pub(super) fn sync_marked(&mut self) {
        self.marked = self.core.composition_range();
    }

    pub(super) fn finish_marked(&mut self) {
        self.core.finish_composition();
        self.sync_marked();
    }

    pub(super) fn cancel_marked(&mut self) {
        self.core.cancel_composition();
        self.sync_marked();
    }

    pub fn receive_document(&mut self, core: &Core, cx: &mut Context<Self>) {
        let sel = self.core.sel;
        let board_at = self.open_board_at();
        let mut next = core.clone();
        next.cancel_composition();
        next.sel = sel;
        next.block_sel = None;
        next.cell_sel = None;
        next.pending_marks = None;
        next.adopt_generations_after(&self.core);
        self.core = next;
        self.core.fix_selection();
        let at = self.core.sel.head.block;
        if self.core.block(at).is_some_and(|b| b.folded && matches!(b.kind, crate::model::BlockKind::Code { .. })) {
            self.core.select_block(at);
            self.toolbar_hidden = true;
        }
        self.core.break_coalescing();
        self.sync_marked();
        self.menu = None;
        self.slash = None;
        self.format_painter = None;
        self.col_sel_drag = None;
        self.ai_rewrite.update(cx, |p, cx| p.close(cx));
        self.explicit_code_lang.clear();
        self.md_preview_hold = None;
        self.items_key = None;
        self.items_synced = None;
        self.item_by_block.clear();
        self.item_base_keys.clear();
        self.item_tops.clear();
        self.heading_orders_gen = None;
        self.tocs.0 = None;
        self.cat_generation = None;
        self.cat_doc_gen = None;
        self.cat_width.0 = None;
        self.ro_doc = self.read_only.then(|| self.core.committed_doc().into_owned());
        self.vim.reset_for_document();
        (self.which_key.0, self.which_key.1) = (false, None);
        self.follow_open_board(board_at, cx);
        self.embeds.height_drag = None;
        self.embeds.invalidate_cache();
        self.refresh_find(false, cx);
        cx.notify();
    }

    pub fn append_loaded_blocks(&mut self, blocks: Vec<Block>) {
        if blocks.is_empty() {
            return;
        }
        if let Some(d) = &mut self.ro_doc {
            d.blocks.extend(blocks.clone());
        }
        self.core.append_loaded(blocks);
        self.items_key = None;
        self.items_synced = None;
        self.item_by_block.clear();
        self.item_base_keys.clear();
        self.item_tops.clear();
        self.heading_orders_gen = None;
        self.tocs.0 = None;
        self.cat_generation = None;
        self.cat_doc_gen = None;
        self.cat_width.0 = None;
    }

    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changed_with_scroll(ScrollIntent::RevealCaret, window, cx);
    }

    pub(super) fn changed_preserving_viewport(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changed_with_scroll(ScrollIntent::PreserveViewport, window, cx);
    }

    fn changed_with_scroll(&mut self, intent: ScrollIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_explicit_code_fence();
        let reveal = intent == ScrollIntent::RevealCaret;
        if reveal {
            self.md_preview_hold = None;
        }
        self.core.equation_on_leave();
        self.sync_marked();
        if reveal { self.core.reveal_caret(); }
        if reveal && !self.core.in_block_mode() && self.core.set_code_folded(self.core.sel.head.block, false) {
            self.keep_read_only_fold();
        }
        if self.core.dirty {
            self.restore_top = None;
            self.caret_row_end = None;
            self.core.dirty = false;
            self.typing = true;
            self.dismiss_mark_bar();
            self.hide_link_card(cx);
            cx.emit(EditorEvent::Changed);
            self.refresh_find(false, cx);
        }
        if reveal {
            self.restore_top = None;
        }
        self.sync_slash();
        self.sync_mention();
        apply_scroll_intent(intent, &mut self.autoscroll, &mut self.reveal);
        self.restart_blink(window, cx);
        cx.notify();
    }

    pub fn typewriter_changed(&mut self, cx: &mut Context<Self>) {
        self.glide = None;
        self.items_key = None;
        if crate::settings::typewriter() && self.reveal.is_none() { self.autoscroll = true; }
        cx.notify();
    }

    pub(super) fn wheel_stops_glide(&mut self) {
        self.restore_top = None;
        self.tw_centred = false;
        if self.glide.take().is_some() && matches!(self.reveal, Some((super::render::Reveal::Caret, _))) {
            self.reveal = None;
        }
    }

    pub fn set_sub_pages(&mut self, pages: Vec<SubPage>, cx: &mut Context<Self>) {
        if self.sub_pages != pages {
            self.sub_pages = pages;
            cx.notify();
        }
    }

    pub(crate) fn receive_file_title(&mut self, title: &str, cx: &mut Context<Self>) {
        self.core.receive_file_title(title);
        self.keep_read_only_title();
        cx.notify();
    }

    pub fn set_title(&mut self, title: &str, cx: &mut Context<Self>) {
        if self.core.doc.title.text == title {
            return;
        }
        let sel = self.core.sel;
        self.core.checkpoint(core::EditKind::Other);
        self.core.doc.title = RichText::plain(title);
        self.core.sel = clamp_title_selection(sel, title);
        self.core.dirty = false;
        self.sync_marked();
        self.keep_read_only_title();
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn guard(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.menu_holds_keys() && self.focus.is_focused(window) {
            false
        } else if self.focus.is_focused(window) {
            true
        } else {
            cx.propagate();
            false
        }
    }

    fn menu_holds_keys(&self) -> bool { matches!(self.menu, Some(Menu::Ctx { .. } | Menu::Block { .. })) }

    pub(super) fn dismiss_mark_bar(&mut self) {
        if matches!(self.menu, Some(Menu::MarkBar { .. })) {
            self.menu = None;
        }
    }

    pub(super) fn set_caret(&mut self, p: Pos, extend: bool) {
        self.md_preview_hold = None;
        self.goal_x_local = None;
        if self.core.is_composing() {
            self.core.finish_composition();
        }
        self.dismiss_mark_bar();
        self.core.cell_sel = None;
        self.core.clear_extra_cursors();
        self.caret_row_end = None;
        if extend {
            self.core.sel.head = p;
        } else {
            self.core.sel = Selection::caret(p);
        }
        self.core.pending_marks = None;
        self.core.break_coalescing();
        self.sync_marked();
        if extend {
            self.toolbar_hidden = false;
        }
    }

    pub fn close_menu_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn sync_slash(&mut self) {
        let Some(s) = self.slash.clone() else { return };
        let sel = self.core.sel;
        let text = self.core.text_of(s.block).map(|t| t.text.clone()).unwrap_or_default();
        let close = !sel.is_collapsed()
            || self.core.in_block_mode()
            || sel.head.block != s.block
            || sel.head.offset < s.start
            || sel.head.offset > text.len()
            || !matches!(text.get(s.trigger..s.start), Some("/") | Some("、"))
            || text.get(s.start..sel.head.offset).is_none_or(|q| q.ends_with("  ") || looks_like_url(q));
        if close {
            self.slash = None;
            return;
        }
        let n = self.slash_results().len();
        if let Some(s) = &mut self.slash {
            s.selected = s.selected.min(n.saturating_sub(1));
        }
    }

    pub fn slash_query(&self) -> String {
        let Some(s) = &self.slash else { return String::new() };
        let text = self.core.text_of(s.block).map(|t| t.text.as_str()).unwrap_or("");
        text.get(s.start..self.core.sel.head.offset).unwrap_or("").to_string()
    }

    pub fn slash_results(&self) -> Vec<usize> {
        if self.slash_tiled() {
            return self.tile_groups().into_iter().flat_map(|(_, g)| g).collect();
        }
        let ranked = if self.slash.is_some() {
            menus::filter_slash(&self.slash_query())
        } else {
            (0..menus::SLASH_ITEMS.len()).collect()
        };
        let (grid, with_text) = (self.slash_grid(), self.slash_grid_text());
        let ranked: Vec<usize> =
            ranked.into_iter().filter(|i| menus::SLASH_ITEMS[*i].group != 0 || menus::basic_visible(menus::SLASH_ITEMS[*i].kind, grid, with_text))
                .filter(|i| !self.markdown || menus::markdown_ok(menus::SLASH_ITEMS[*i].kind))
                .collect();
        let mut groups: Vec<usize> = vec![];
        for i in &ranked {
            let g = menus::SLASH_ITEMS[*i].group;
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        groups
            .iter()
            .flat_map(|g| ranked.iter().copied().filter(move |i| menus::SLASH_ITEMS[*i].group == *g))
            .collect()
    }

    pub fn slash_tiled(&self) -> bool {
        crate::settings::insert_tiles() && self.slash_cols.get() >= 3 && self.slash_grid()
    }

    pub(super) fn list_selected_mut(&mut self) -> Option<&mut usize> {
        match (&mut self.slash, &mut self.menu) {
            (Some(s), _) => Some(&mut s.selected),
            (None, Some(Menu::Add { selected, .. })) => Some(selected),
            (None, Some(Menu::Block { sub: Some(BlockSub::Add(selected)), .. })) => Some(selected),
            _ => None,
        }
    }

    pub fn tile_groups(&self) -> Vec<(&'static str, Vec<usize>)> {
        let with_text = self.slash_grid_text();
        menus::TILES.iter()
            .map(|g| (g.title, g.kinds.iter().copied()
                .filter(|k| *k != SlashKind::Text || with_text)
                .filter(|k| !self.markdown || menus::markdown_ok(*k))
                .map(menus::item_of).collect::<Vec<_>>()))
            .filter(|(_, g)| !g.is_empty())
            .collect()
    }

    pub fn tile_layout(&self) -> Vec<Vec<usize>> {
        let groups: Vec<Vec<usize>> = self.tile_groups().into_iter().map(|(_, g)| g).collect();
        let mut start = vec![0];
        for g in &groups { start.push(start.last().unwrap() + g.len()) }
        menus::tile_columns(&groups, self.slash_cols.get()).into_iter().map(|r| (start[r.start]..start[r.end]).collect()).collect()
    }

    pub fn slash_grid(&self) -> bool {
        match &self.slash {
            Some(_) => self.slash_query().is_empty(),
            None => matches!(self.menu, Some(Menu::Add { .. }) | Some(Menu::Block { sub: Some(BlockSub::Add(_)), .. })),
        }
    }

    pub fn slash_grid_text(&self) -> bool {
        match &self.slash {
            Some(s) => self.core.text_of(s.block).is_some_and(|t| t.text.len() > s.start - s.trigger),
            None => matches!(self.menu, Some(Menu::Block { .. })),
        }
    }

    fn maybe_open_slash(&mut self, trigger_len: usize) {
        let h = self.core.sel.head;
        if h.block == TITLE || self.core.is_code(h.block) || h.offset < trigger_len {
            return;
        }
        if !self.core.kind_of(h.block).is_some_and(|k| k.has_text()) {
            return;
        }
        let trigger = h.offset - trigger_len;
        let text = &self.core.text_of(h.block).unwrap().text;
        let before = &text[..trigger];
        if before.is_empty() || before.ends_with(char::is_whitespace) {
            self.slash = Some(Slash { block: h.block, trigger, start: h.offset, selected: 0, pick: false });
            self.slash_scroll.set_offset(Point::default());
        }
    }

    fn list_menu_key(&mut self, key: ListKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.mention.is_some() {
            return match key {
                ListKey::Up | ListKey::Down => self.mention_key(Some(matches!(key, ListKey::Up)), false, false, window, cx),
                ListKey::Enter => self.mention_key(None, true, false, window, cx),
                ListKey::Close | ListKey::Left | ListKey::Right => false,
                ListKey::CloseAndPass => {
                    self.mention = None;
                    false
                }
            };
        }
        let add = matches!(self.menu, Some(Menu::Add { .. }));
        if self.slash.is_none() && !add {
            return false;
        }
        if self.marked_range().is_some() && self.slash.is_some() {
            return false;
        }
        if self.slash_tiled() && matches!(key, ListKey::Up | ListKey::Down | ListKey::Left | ListKey::Right) {
            let cols = self.tile_layout();
            let cur = self.list_selected_mut().map_or(0, |s| *s);
            let found = cols.iter().enumerate().find_map(|(c, col)| col.iter().position(|p| *p == cur).map(|r| (c, r)));
            let (c, r) = found.unwrap_or((0, 0));
            let nc = cols.len().max(1);
            let to = match key {
                _ if found.is_none() => cols[0][0],
                ListKey::Up => cols[c][(r + cols[c].len() - 1) % cols[c].len()],
                ListKey::Down => cols[c][(r + 1) % cols[c].len()],
                _ => {
                    let c2 = if matches!(key, ListKey::Left) { (c + nc - 1) % nc } else { (c + 1) % nc };
                    cols[c2][r.min(cols[c2].len() - 1)]
                }
            };
            if let Some(s) = self.list_selected_mut() {
                *s = to;
            }
            cx.notify();
            return true;
        }
        let grid = self.slash_grid();
        let results = self.slash_results();
        let n = results.len();
        let cur = match (&self.slash, &self.menu) {
            (Some(s), _) => s.selected,
            (None, Some(Menu::Add { selected, .. })) => *selected,
            _ => 0,
        };
        let set = |e: &mut Editor, v: usize| {
            if let Some(s) = &mut e.slash {
                s.selected = v;
                s.pick = false;
            } else if let Some(Menu::Add { selected, .. }) = &mut e.menu {
                *selected = v;
            }
            let mut child = 0;
            let mut last = usize::MAX;
            for (k, i) in results.iter().enumerate() {
                let g = menus::SLASH_ITEMS[*i].group;
                if g != last {
                    last = g;
                    child += 1;
                }
                if k == v {
                    break;
                }
                if !(grid && g == 0) {
                    child += 1;
                }
            }
            if grid && results.get(v).is_some_and(|i| menus::SLASH_ITEMS[*i].group > 0) {
                child += 1;
            }
            e.slash_scroll.scroll_to_item(child);
        };
        let cells = if grid { results.iter().take_while(|i| menus::SLASH_ITEMS[**i].group == 0).count() } else { 0 };
        let (prev, next) = (if cur >= n { n.saturating_sub(1) } else { (cur + n - 1) % n.max(1) }, if cur >= n { 0 } else { (cur + 1) % n.max(1) });
        let sized = results.get(cur).is_some_and(|i| matches!(menus::SLASH_ITEMS[*i].kind, menus::SlashKind::Table | menus::SlashKind::Grid));
        if let Some(s) = self.slash.as_mut().filter(|_| !grid && !add) {
            match key {
                ListKey::Right if sized => { s.pick = true; cx.notify(); return true }
                ListKey::Left if s.pick => { s.pick = false; cx.notify(); return true }
                _ => {}
            }
        }
        let key = match key {
            ListKey::Left | ListKey::Right if !grid => ListKey::Close,
            k => k,
        };
        match key {
            _ if n == 0 && matches!(key, ListKey::Up | ListKey::Down | ListKey::Left | ListKey::Right) => {}
            ListKey::Left => set(self, prev),
            ListKey::Right => set(self, next),
            ListKey::Up if cur < cells => set(self, if cur >= menus::GRID_COLS { cur - menus::GRID_COLS } else { n - 1 }),
            ListKey::Up if cur == cells && cells > 0 => set(self, (cells - 1) / menus::GRID_COLS * menus::GRID_COLS),
            ListKey::Up => set(self, prev),
            ListKey::Down if cur < cells => set(self, if cur + menus::GRID_COLS < cells { cur + menus::GRID_COLS } else if cells < n { cells } else { 0 }),
            ListKey::Down => set(self, next),
            ListKey::Enter => match results.get(cur) {
                Some(i) => {
                    let kind = menus::SLASH_ITEMS[*i].kind;
                    self.run_slash(kind, window, cx);
                    return true;
                }
                None if !add => {
                    self.slash = None;
                    cx.notify();
                    return false;
                }
                None => {
                    self.slash = None;
                    self.menu = None;
                }
            },
            ListKey::Close => {
                self.slash = None;
                if add {
                    self.menu = None;
                }
            }
            ListKey::CloseAndPass => {
                self.slash = None;
                if add {
                    self.menu = None;
                }
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    pub fn new_callout_kind(&self) -> BlockKind {
        let s = super::emoji::callout_setting();
        let mut k = menus::callout(s.emoji.as_deref());
        if let BlockKind::Callout { bg: b, border: bo, .. } = &mut k
            && (s.bg.is_some() || s.border.is_some())
        {
            *b = s.bg.map(ColorName);
            *bo = s.border.map(ColorName);
        }
        k
    }

    pub fn run_slash(&mut self, kind: SlashKind, window: &mut Window, cx: &mut Context<Self>) {
        self.run_slash_sized(kind, None, window, cx)
    }

    pub fn run_slash_sized(&mut self, kind: SlashKind, size: Option<(usize, usize)>, window: &mut Window, cx: &mut Context<Self>) {
        self.run_slash_with(kind, size, crate::model::ButtonAction::OpenLink, window, cx)
    }

    pub(super) fn run_slash_button(&mut self, action: crate::model::ButtonAction, window: &mut Window, cx: &mut Context<Self>) {
        self.run_slash_with(SlashKind::Button, None, action, window, cx)
    }

    fn run_slash_with(
        &mut self,
        kind: SlashKind,
        size: Option<(usize, usize)>,
        action: crate::model::ButtonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.markdown && !menus::markdown_ok(kind) { return; }
        if let Some(s) = self.slash.take() {
            let end = self.core.sel.head.offset.max(s.start);
            self.core.set_single_sel(Selection { anchor: Pos::new(s.block, s.trigger), head: Pos::new(s.block, end) });
            self.core.delete_selection();
        }
        if let Some(Menu::Block { block, sub: Some(BlockSub::Add(_)) }) = self.menu {
            self.core.clear_block_sel();
            let b = Block::text("");
            let id = b.id;
            self.core.checkpoint(core::EditKind::Other);
            self.core.insert_after(block, b);
            self.menu = Some(Menu::Add { block: id, selected: 0 });
        }
        if let Some(Menu::Add { block, .. }) = self.menu {
            self.core.clear_block_sel();
            self.core.set_single_sel(Selection::caret(Pos::new(block, 0)));
        }
        self.menu = None;
        self.hover = None;
        let id = self.core.sel.head.block;
        let empty = self
            .core
            .block(id)
            .is_some_and(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty());
        let turn = match kind {
            SlashKind::Text => Some(BlockKind::Text),
            SlashKind::Heading(l) => Some(menus::heading(l)),
            SlashKind::Ordered => Some(BlockKind::Ordered { seq: None }),
            SlashKind::Bullet => Some(BlockKind::Bullet),
            SlashKind::Todo => Some(BlockKind::Todo { done: false }),
            SlashKind::Code => Some(BlockKind::new_code(None)),
            SlashKind::Quote => Some(BlockKind::Quote),
            SlashKind::Callout => Some(self.new_callout_kind()),
            _ => None,
        };
        if let Some(k) = turn {
            if empty {
                self.core.turn_into(&[id], k);
            } else {
                let container = matches!(k, BlockKind::Quote | BlockKind::Callout { .. });
                let b = if container {
                    Block::new(k, RichText::default()).with_children(vec![Block::text("")])
                } else {
                    Block::new(k, RichText::default())
                };
                let child = b.children.first().map(|c| c.id);
                let nid = self.core.insert_block(b);
                self.core.sel = Selection::caret(Pos::new(child.unwrap_or(nid), 0));
            }
            return self.changed(window, cx);
        }
        match kind {
            SlashKind::Formula => {
                if let Some(p) = self.core.insert_equation("") {
                    self.changed(window, cx);
                    return self.open_equation_editor(p, window, cx);
                }
            }
            SlashKind::Button => return self.insert_new_button(action, window, cx),
            SlashKind::Reminder => return self.insert_new_reminder(window, cx),
            SlashKind::Divider => {
                let k = BlockKind::Divider;
                let nid = self.core.insert_block(Block::new(k, RichText::default()));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
            }
            SlashKind::Countdown => {
                let nid = self.core.insert_block(Block::new(BlockKind::Countdown(Default::default()), RichText::default()));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
                self.changed(window, cx);
                return self.open_countdown(nid, window, cx);
            }
            SlashKind::Board => {
                let nid = self.core.insert_block(Block::new(BlockKind::Board(std::sync::Arc::default()), RichText::default()));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
                self.changed(window, cx);
                return self.open_board(nid, window, cx);
            }
            SlashKind::DataTable => {
                let Some(src) = new_table_file() else { return };
                let nid = self.core.insert_block(Block::new(BlockKind::DataTable(crate::table::TableRef::new(src)), RichText::default()));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
                return self.changed(window, cx);
            }
            SlashKind::Embed => {
                return self.open_embed_picker(window, cx);
            }
            SlashKind::Table => {
                let (rows, cols) = size.unwrap_or((3, 3));
                self.insert_table(rows, cols)
            }
            SlashKind::Grid => {
                let n = size.map_or(2, |s| s.1);
                let cols: Vec<Block> = (0..n)
                    .map(|_| Block::new(BlockKind::Column { ratio: 1. / n as f32 }, RichText::default()).with_children(vec![Block::text("")]))
                    .collect();
                let first = cols[0].children[0].id;
                let g = Block::new(BlockKind::Grid, RichText::default()).with_children(cols);
                let nid = self.core.insert_block(g);
                self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(first, 0));
            }
            SlashKind::Image => self.pick_image(window, cx),
            SlashKind::File => self.pick_files(window, cx),
            SlashKind::Link => {
                let h = self.core.sel.head;
                self.open_link_panel(h.block, h.offset..h.offset, false, window, cx);
            }
            _ => {}
        }
        self.changed(window, cx);
    }

    fn insert_table(&mut self, rows: usize, cols: usize) {
        let t = Table {
            col_widths: vec![100.; cols],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: (0..rows).map(|_| (0..cols).map(|_| TableCell::empty()).collect()).collect(),
            nowrap: vec![],
        };
        let first = t.rows[0][0].blocks[0].id;
        let nid = self.core.insert_block(Block::new(BlockKind::Table(t), RichText::default()));
        self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(first, 0));
    }

    pub(super) fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(crate::settings::text("插入图片").into()),
            extensions: Some(super::image::PICKABLE.iter().map(|e| SharedString::from(*e)).collect()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |e, window, cx| e.insert_image_files(&paths, window, cx));
            }
        })
        .detach();
    }

    fn insert_image_files(&mut self, paths: &[std::path::PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if paths.len() < 2 {
            for p in paths { self.insert_image_file(p, window, cx) }
            return;
        }
        let mut blocks = vec![];
        for p in paths {
            match super::image::image_block_from_file(p) {
                Ok(mut b) => { self.size_new_image(&mut b); blocks.push(b) }
                Err(msg) => self.toast(msg, cx),
            }
        }
        if blocks.is_empty() { return }
        let mut blocks = self.gallery(blocks, Some(self.core.sel.head.block));
        blocks.push(Block::text(""));
        self.core.paste_blocks(blocks);
        self.changed(window, cx);
    }

    fn insert_image_file(&mut self, p: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let mut b = match super::image::image_block_from_file(p) {
            Ok(b) => b,
            Err(msg) => return self.toast(msg, cx),
        };
        self.size_new_image(&mut b);
        let nid = self.core.insert_block(b);
        let p = self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(p, 0));
        self.changed(window, cx);
    }

    pub(super) fn selection_to_equation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.in_block_mode() {
            let ids = self.core.selected_blocks();
            if ids.len() == 1
                && self.core.block(ids[0]).is_some_and(|b| b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }) && !b.text.is_empty())
            {
                let id = ids[0];
                let len = self.core.len_of(id);
                self.core.clear_block_sel();
                self.core.sel = Selection { anchor: Pos::new(id, 0), head: Pos::new(id, len) };
            } else {
                return self.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::text("只有同一段里的文字能转为公式"), cx);
            }
        }
        let Some(p) = self.core.selection_to_equation() else {
            return self.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::text("只有同一段里的文字能转为公式"), cx);
        };
        self.changed(window, cx);
        self.open_equation_editor(p, window, cx);
    }

    pub fn open_equation_editor(&mut self, p: Pos, window: &mut Window, cx: &mut Context<Self>) {
        let Some(src) = self.core.equation_source(p) else { return };
        self.eq_field.update(cx, |f, cx| {
            f.set_text(&src, cx);
            f.select_all_text(cx);
        });
        self.core.clear_block_sel();
        self.core.break_coalescing();
        self.core.set_single_sel(Selection { anchor: p, head: Pos::new(p.block, p.offset + core::EQUATION.len()) });
        self.dragging = false;
        self.menu = Some(Menu::Equation { block: p.block, offset: p.offset });
        self.focus_equation_field(8, window, cx);
        cx.notify();
    }

    fn focus_equation_field(&mut self, tries: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Equation { block, offset }) = self.menu else { return };
        if tries > 0 && self.cache.borrow().get(&block).and_then(|l| l.equation_bounds(offset)).is_none() {
            return cx.on_next_frame(window, move |e, window, cx| e.focus_equation_field(tries - 1, window, cx));
        }
        let fh = self.eq_field.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
    }

    fn close_equation_editor(&mut self, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Equation { block, offset }) = self.menu.take() else { return };
        self.core.break_coalescing();
        let o = if after { offset + core::EQUATION.len() } else { offset };
        self.core.set_single_sel(Selection::caret(Pos::new(block, o)));
        window.focus(&self.focus, cx);
        self.restart_blink(window, cx);
        cx.notify();
    }

    fn on_link_field(&mut self, ev: &TextFieldEvent, text: bool, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TextFieldEvent::Submit => self.submit_link(window, cx),
            TextFieldEvent::Cancel => self.close_link_panel(window, cx),
            TextFieldEvent::Tab | TextFieldEvent::ShiftTab => {
                if let Some(Menu::Link { only_link: false, .. }) = self.menu {
                    let f = if text { &self.link_field } else { &self.link_text_field };
                    let fh = f.read(cx).focus_handle(cx);
                    f.update(cx, |f, cx| f.select_all_text(cx));
                    window.focus(&fh, cx);
                }
                cx.notify();
            }
            _ => cx.notify(),
        }
    }

    fn sync_explicit_code_fence(&mut self) {
        if let Some((bid, lang)) = self.core.take_explicit_code_fence() {
            self.explicit_code_lang.insert(bid);
            self.last_lang = lang.clone();
            crate::settings::remember_code_lang(&lang);
        }
    }

    fn is_previewable_md_code(&self, id: BlockId) -> bool {
        is_previewable_md_code_in(&self.core, id)
    }

    pub(super) fn md_preview_held_id(&self) -> Option<BlockId> {
        let id = self.md_preview_hold?;
        if self.read_only
            || self.core.in_block_mode()
            || self.core.cell_sel.is_some()
            || self.core.sel.head.block != id
        {
            return None;
        }
        self.is_previewable_md_code(id).then_some(id)
    }

    pub(super) fn md_preview_held(&self) -> bool {
        self.md_preview_held_id().is_some()
    }

    fn md_preview_escape_target(&self) -> Option<BlockId> {
        md_preview_escape_target_in(&self.core, self.read_only, self.md_preview_hold)
    }

    pub(super) fn enter_code_preview(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.md_preview_hold = None;
        self.finish_marked();
        self.core.clear_block_sel();
        self.core.cell_sel = None;
        self.menu = None;
        self.slash = None;
        self.dismiss_mark_bar();
        self.hide_link_card(cx);
        self.core.break_coalescing();
        self.core.caret_to_end_of(id);
        self.vim_after_pointer();
        self.time_which_key(cx);
        window.focus(&self.focus, cx);
        if self.core.equation_on_leave() {
            self.changed_preserving_viewport(window, cx);
        } else {
            self.restart_blink(window, cx);
            cx.notify();
        }
    }

    pub(super) fn keep_code_preview_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn set_lang(&mut self, block: BlockId, lang: &str, window: &mut Window, cx: &mut Context<Self>) {
        let was_md = matches!(self.core.kind_of(block), Some(BlockKind::Code { lang: prev, .. }) if super::render::is_markdown_lang(prev));
        let keep_hold = self.md_preview_hold == Some(block);
        let intent = apply_set_lang(&mut self.core, &mut self.explicit_code_lang, &mut self.last_lang, block, lang);
        let hold_md = !self.read_only
            && (!was_md || keep_hold)
            && super::render::is_markdown_lang(lang)
            && !self.core.in_block_mode()
            && self.core.cell_sel.is_none()
            && self.core.sel.head.block == block
            && self.is_previewable_md_code(block);
        self.md_preview_hold = hold_md.then_some(block);
        if hold_md {
            if !self.core.sel.is_collapsed() {
                self.core.set_single_sel(Selection::caret(self.core.sel.head));
            } else {
                self.core.clear_extra_cursors();
            }
            self.vim_enter_normal_for_hold(cx);
        }
        self.close_menu_focus(window, cx);
        self.changed_with_scroll(intent, window, cx);
    }

    pub fn open_lang_menu(&mut self, block: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.lang_field.update(cx, |f, cx| f.set_text("", cx));
        self.menu = Some(Menu::Lang { block, selected: 0 });
        let fh = self.lang_field.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
    }

    pub fn apply_color(&mut self, text: Option<Option<ColorName>>, bg: Option<Option<ColorName>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.markdown { return; }
        let name = |c: &Option<Option<ColorName>>| c.as_ref().map(|c| c.as_ref().map(|c| c.0.clone()));
        crate::settings::remember_last_colors(name(&text), name(&bg));
        let (t, b) = (&text, &bg);
        let f = move |m: &mut Marks| {
            if let Some(t) = t {
                m.text_color = t.clone();
            }
            if let Some(b) = b {
                m.bg_color = b.clone();
            }
        };
        match self.whole_blocks() {
            Some(ids) => self.core.apply_marks_to_blocks(&ids, f),
            None if self.vim_enabled() => self.vim.format(&mut self.core, |core| core.apply_marks(f)),
            None => self.core.apply_marks(f),
        }
        self.changed(window, cx);
    }

    fn trigger_annotation_reveals(&self) {
        if let Some(ids) = self.whole_blocks() {
            for id in ids {
                super::annotate::start_reveal(id, 0);
            }
            return;
        }
        if self.core.sel.is_collapsed() {
            if let Some((r, _)) = self.core.annotation_span_at(self.core.sel.head) {
                super::annotate::start_reveal(self.core.sel.head.block, r.start);
            }
            return;
        }
        let us = self.core.units();
        for u in &us {
            if !u.text || u.id == core::TITLE { continue }
            if let Some(r) = self.core.range_in(u.id, &us).filter(|r| !r.is_empty()) {
                super::annotate::start_reveal(u.id, r.start);
            }
        }
    }

    pub fn apply_annotation(&mut self, ann: Option<Annotation>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(a) = &ann {
            remember_last_annotation(a.clone());
            self.trigger_annotation_reveals();
        }
        if self.whole_blocks().is_none() && self.vim_enabled() {
            let a = ann.clone();
            self.vim.format(&mut self.core, |core| core.set_annotation(a.clone()));
        } else {
            self.core.set_annotation(ann);
        }
        self.changed_preserving_viewport(window, cx);
    }

    pub fn toggle_last_annotation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ann = last_annotation();
        let clearing = self.core.annotation_at_selection().as_ref() == Some(&ann);
        if clearing {
            self.apply_annotation(None, window, cx);
        } else {
            self.apply_annotation(Some(ann), window, cx);
        }
    }

    pub fn update_mark_bar(&mut self, block: BlockId, range: Range<usize>, ann: Option<Annotation>, window: &mut Window, cx: &mut Context<Self>) {
        let keep = ann.is_some();
        if let Some(a) = &ann {
            remember_last_annotation(a.clone());
            super::annotate::start_reveal(block, range.start);
        } else {
            self.menu = None;
        }
        self.core.set_annotation_in_range(block, range.clone(), ann);
        self.changed_preserving_viewport(window, cx);
        if keep && !self.read_only {
            let probe = Pos::new(block, range.start.saturating_add(1).min(range.end));
            if let Some((resolved, _)) = self.core.annotation_span_at(probe) {
                self.menu = Some(Menu::MarkBar { block, range: resolved });
            }
        }
    }

    pub fn set_block_bg(&mut self, block: BlockId, bg: Option<ColorName>, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids = self.core.block_sel_ids();
        if !ids.contains(&block) {
            ids = vec![block];
        }
        self.core.set_block_bg(&ids, bg);
        self.changed_preserving_viewport(window, cx);
    }

    pub fn whole_blocks(&self) -> Option<Vec<BlockId>> {
        if self.core.cell_sel.is_some() {
            Some(self.core.cell_text_blocks())
        } else if self.core.in_block_mode() {
            Some(self.core.text_blocks_in(&self.core.block_sel_ids()))
        } else {
            None
        }
    }

    pub fn current_colors(&self) -> (Option<ColorName>, Option<ColorName>) {
        let p = if let Some(ids) = self.whole_blocks() {
            ids.into_iter()
                .find(|&id| id != TITLE && !self.core.is_code(id) && self.core.text_of(id).is_some_and(|t| !t.is_empty()))
                .map(|id| Pos::new(id, 0))
        } else {
            Some(self.core.ordered().0)
        };
        let Some(p) = p else { return (None, None) };
        let m = self
            .core
            .text_of(p.block)
            .and_then(|t| t.spans().find(|(r, _)| r.start <= p.offset && p.offset < r.end).map(|(_, m)| m.clone()))
            .unwrap_or_default();
        (m.text_color, m.bg_color)
    }

    pub fn set_callout(
        &mut self,
        block: BlockId,
        f: impl FnOnce(&mut Option<ColorName>, &mut Option<ColorName>, &mut Option<ColorName>, &mut String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.core.checkpoint(core::EditKind::Other);
        if let Some(b) = self.core.block_mut(block)
            && let BlockKind::Callout { emoji, bg, border, text_color, .. } = &mut b.kind
        {
            let old = emoji.clone();
            f(bg, border, text_color, emoji);
            let name = |c: &Option<ColorName>| c.as_ref().map(|c| c.0.clone());
            let picked = (*emoji != old).then(|| emoji.clone());
            super::emoji::save_callout(name(bg).as_deref(), name(border).as_deref(), picked.as_deref());
        }
        self.changed_preserving_viewport(window, cx);
    }

    pub fn toggle_mark(&mut self, which: Mark, window: &mut Window, cx: &mut Context<Self>) {
        let (get, set): (fn(&Marks) -> bool, fn(&mut Marks, bool)) = match which {
            Mark::Bold => (|m| m.bold, |m, v| m.bold = v),
            Mark::Italic => (|m| m.italic, |m, v| m.italic = v),
            Mark::Underline => (|m| m.underline, |m, v| m.underline = v),
            Mark::Strike => (|m| m.strike, |m, v| m.strike = v),
            Mark::Code => (|m| m.code, |m, v| m.code = v),
        };
        if self.whole_blocks().is_none() && self.vim_enabled() {
            self.vim.format(&mut self.core, |core| core.toggle_mark(get, set));
        } else {
            self.core.toggle_mark(get, set);
        }
        self.changed(window, cx);
    }

    pub fn mark_active(&self, get: fn(&Marks) -> bool) -> bool {
        self.core.mark_active(get)
    }

    pub fn turn(&mut self, kind: BlockKind, toggle: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.core.selected_blocks();
        for id in &ids {
            self.explicit_code_lang.remove(id);
        }
        let kind = match kind {
            BlockKind::Code { .. } => BlockKind::new_code(None),
            BlockKind::Callout { .. } => self.new_callout_kind(),
            k => k,
        };
        if toggle {
            self.core.toggle_turn_into(&ids, kind);
        } else {
            self.core.turn_into(&ids, kind);
        }
        self.changed(window, cx);
    }

    pub fn align(&mut self, a: Align, window: &mut Window, cx: &mut Context<Self>) {
        if self.markdown {
            if a != Align::Justify && (self.core.cell_sel.is_some() || self.core.cell_of(self.core.sel.head.block).is_some()) {
                self.core.table_align_columns(a);
                self.changed(window, cx);
            }
            return;
        }
        let mut ids = self.core.selected_blocks();
        if a == Align::Justify {
            ids.retain(|id| self.justify_allowed(*id));
            if ids.is_empty() {
                return;
            }
        }
        self.core.set_align(&ids, a);
        self.changed(window, cx);
    }

    fn justify_allowed(&self, id: BlockId) -> bool {
        menus::justify_offered(&self.core, id)
    }

    pub fn current_align(&self) -> Align {
        self.core.selected_blocks().first().and_then(|id| self.core.block(*id)).map(|b| b.align).unwrap_or_default()
    }

    fn move_h(&mut self, right: bool, word: bool, extend: bool) {
        if self.core.has_extra_cursors() {
            self.caret_row_end = None;
            self.core.move_horizontal(right, word, extend);
            return;
        }
        let s = self.core.sel;
        let rtl = self.core.text_of(s.head.block).is_some_and(|t| {
            let o = s.head.offset.min(t.text.len());
            let start = t.text[..o].rfind('\n').map_or(0, |i| i + 1);
            super::bidi::rtl_line(t.text[start..].split('\n').next().unwrap_or(""))
        });
        let right = right != rtl;
        if !extend && !s.is_collapsed() {
            let (a, b) = self.core.ordered();
            self.set_caret(if right { b } else { a }, false);
            return;
        }
        let h = s.head;
        let us = self.core.units();
        let Some(i) = us.iter().position(|u| u.id == h.block) else { return };
        if us[i].text {
            let text = self.core.text_of(h.block).map(|t| t.text.clone()).unwrap_or_default();
            let at_row_end = self.caret_row_end == Some((h.block, h.offset));
            let starts_row = self.cache.borrow().get(&h.block).is_some_and(|l| l.starts_row(h.offset));
            if !word && right && at_row_end {
                return self.set_caret(Pos::new(h.block, h.offset), extend);
            }
            if !word && !right && starts_row && !at_row_end && h.offset > 0 {
                self.set_caret(Pos::new(h.block, h.offset), extend);
                self.caret_row_end = Some((h.block, h.offset));
                return;
            }
            if right && h.offset < text.len() {
                let o = if word { core::next_word(&text, h.offset) } else { core::next_grapheme(&text, h.offset) };
                return self.set_caret(Pos::new(h.block, o), extend);
            }
            if !right && h.offset > 0 {
                let o = if word { core::prev_word(&text, h.offset) } else { core::prev_grapheme(&text, h.offset) };
                return self.set_caret(Pos::new(h.block, o), extend);
            }
        }
        if right {
            if let Some(n) = us.get(i + 1) {
                self.set_caret(Pos::new(n.id, 0), extend);
            }
        } else if i > 0 {
            let p = us[i - 1].id;
            let len = self.core.len_of(p);
            self.set_caret(Pos::new(p, len), extend);
        }
    }

    fn move_v(&mut self, down: bool, extend: bool) { self.move_v_in(down, extend, false) }

    pub(super) fn move_v_vim(&mut self, down: bool, extend: bool) { self.move_v_in(down, extend, true) }

    fn move_v_in(&mut self, down: bool, extend: bool, vim: bool) {
        if (!vim || self.vim.mode == fdl_core::editor::vim::VimMode::Insert) && self.core.has_extra_cursors() {
            self.caret_row_end = None;
            self.goal_x_local = None;
            if down {
                self.core.move_down(extend);
            } else {
                self.core.move_up(extend);
            }
            return;
        }
        let h = self.core.sel.head;
        let us = self.core.units();
        let Some(i) = us.iter().position(|u| u.id == h.block) else { return };
        let unwrapped_code = matches!(self.core.kind_of(h.block), Some(BlockKind::Code { wrap: false, .. }));
        let cache = self.cache.clone();
        let cache = cache.borrow();
        let goal = self
            .goal_x
            .or_else(|| {
                cache.get(&h.block).map(|l| {
                    if self.caret_row_end == Some((h.block, h.offset)) { l.position_at_row_end(h.offset).x } else { l.position_for(h.offset).x }
                })
            })
            .unwrap_or_default();
        if us[i].text
            && !self.md_preview_held()
            && let Some(l) = cache.get(&h.block)
            && !l.rows.is_empty()
        {
            let ri = l.row_index_for_caret(h.offset, self.caret_row_end == Some((h.block, h.offset)));
            let target = if down { (ri + 1 < l.rows.len()).then_some(ri + 1) } else { ri.checked_sub(1) };
            if let Some(t) = target {
                let (target_x, local_goal) = if unwrapped_code {
                    let local = self
                        .goal_x_local
                        .filter(|(b, _)| *b == h.block)
                        .map(|(_, x)| x)
                        .unwrap_or_else(|| {
                            let cx_x = if self.caret_row_end == Some((h.block, h.offset)) {
                                l.position_at_row_end(h.offset).x
                            } else {
                                l.position_for(h.offset).x
                            };
                            cx_x - l.bounds.left()
                        });
                    (l.bounds.left() + local, Some((h.block, local)))
                } else {
                    (goal, None)
                };
                let (o, at_row_end) = l.caret_in_row(t, target_x);
                drop(cache);
                self.set_caret(Pos::new(h.block, o), extend);
                self.caret_row_end = at_row_end.then_some((h.block, o));
                self.goal_x = Some(target_x);
                self.goal_x_local = local_goal;
                return;
            }
        }
        if extend && h.block != TITLE && !vim {
            drop(cache);
            if let Some(s) = self.core.cell_edge_sel(h.block, down) {
                self.core.select_cells(s);
                self.goal_x = None;
                return;
            }
            let len = self.core.len_of(h.block);
            if us[i].text && !down && h.offset > 0 {
                self.set_caret(Pos::new(h.block, 0), true);
            } else if us[i].text && down && h.offset < len {
                self.set_caret(Pos::new(h.block, len), true);
            } else {
                self.core.extend_into_blocks(down);
            }
            return;
        }
        let next = match self.core.cell_vertical(&us, i, down) {
            Some(k) => k.map(|k| &us[k]),
            None if down => us.get(i + 1),
            None => i.checked_sub(1).map(|k| &us[k]),
        };
        let p = match next {
            Some(u) if u.text => {
                let o = cache
                    .get(&u.id)
                    .filter(|l| !l.rows.is_empty())
                    .map(|l| l.index_in_row(if down { 0 } else { l.rows.len() - 1 }, goal))
                    .unwrap_or(0);
                Pos::new(u.id, o.min(self.core.len_of(u.id)))
            }
            Some(u) => Pos::new(u.id, 0),
            None if vim => return,
            None if down && h.block != TITLE => {
                drop(cache);
                let id = self.core.trailing_line();
                self.set_caret(Pos::new(id, 0), false);
                self.goal_x = None;
                return;
            }
            None if down => Pos::new(h.block, self.core.len_of(h.block)),
            None => Pos::new(h.block, 0),
        };
        drop(cache);
        self.set_caret(p, extend);
        self.goal_x = Some(goal);
    }

    fn line_edge(&mut self, end: bool, extend: bool) {
        if self.core.has_extra_cursors() {
            let cache = self.cache.borrow();
            let step_one = |s: Selection| -> Selection {
                let h = s.head;
                let o = match cache.get(&h.block) {
                    Some(l) if !l.rows.is_empty() => {
                        let ri = l.row_index_for_caret(h.offset, false);
                        let r = &l.rows[ri];
                        if end { r.range.end } else { r.range.start }
                    }
                    _ => if end { self.core.len_of(h.block) } else { 0 },
                };
                let next = Pos::new(h.block, o.min(self.core.len_of(h.block)));
                if extend { Selection { anchor: s.anchor, head: next } } else { Selection::caret(next) }
            };
            let primary = step_one(self.core.sel);
            let extras: Vec<Selection> = self.core.extra_sels.iter().copied().map(step_one).collect();
            drop(cache);
            self.caret_row_end = None;
            self.core.set_multi_selections(primary, extras);
            return;
        }
        let h = self.core.sel.head;
        let (o, at_row_end) = {
            let cache = self.cache.borrow();
            match cache.get(&h.block) {
                Some(l) if !l.rows.is_empty() => {
                    let ri = l.row_index_for_caret(h.offset, self.caret_row_end == Some((h.block, h.offset)));
                    let r = &l.rows[ri];
                    if end { (r.range.end, l.row_wraps(ri)) } else { (r.range.start, false) }
                }
                _ => {
                    if end {
                        (self.core.len_of(h.block), false)
                    } else {
                        (0, false)
                    }
                }
            }
        };
        self.set_caret(Pos::new(h.block, o), extend);
        self.caret_row_end = at_row_end.then_some((h.block, o));
    }

    fn on_move_left(&mut self, _: &k::MoveLeft, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Left, window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.block_sel_horizontal(false);
        } else {
            self.goal_x = None;
            self.move_h(false, false, false);
        }
        if self.core.in_block_mode() {
            self.toolbar_hidden = true;
        }
        self.changed(window, cx);
    }

    fn on_move_right(&mut self, _: &k::MoveRight, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Right, window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.block_sel_horizontal(true);
        } else {
            self.goal_x = None;
            self.move_h(true, false, false);
        }
        if self.core.in_block_mode() {
            self.toolbar_hidden = true;
        }
        self.changed(window, cx);
    }

    fn on_move_up(&mut self, _: &k::MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Up, window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.block_sel_move(false, false);
        } else {
            self.move_v(false, false);
        }
        if self.core.in_block_mode() {
            self.toolbar_hidden = true;
        }
        self.changed(window, cx);
    }

    fn on_move_down(&mut self, _: &k::MoveDown, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Down, window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.block_sel_move(true, false);
        } else {
            self.move_v(true, false);
        }
        if self.core.in_block_mode() {
            self.toolbar_hidden = true;
        }
        self.changed(window, cx);
    }

    fn on_select_left(&mut self, _: &k::SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        if !self.core.in_block_mode() {
            self.goal_x = None;
            self.move_h(false, false, true);
        }
        self.changed(window, cx);
    }

    fn on_select_right(&mut self, _: &k::SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        if !self.core.in_block_mode() {
            self.goal_x = None;
            self.move_h(true, false, true);
        }
        self.changed(window, cx);
    }

    fn on_select_up(&mut self, _: &k::SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        if self.core.in_block_mode() {
            self.core.block_sel_move(false, true);
            self.toolbar_hidden = false;
        } else {
            self.move_v(false, true);
        }
        self.changed(window, cx);
    }

    fn on_select_down(&mut self, _: &k::SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        if self.core.in_block_mode() {
            self.core.block_sel_move(true, true);
            self.toolbar_hidden = false;
        } else {
            self.move_v(true, true);
        }
        self.changed(window, cx);
    }

    fn on_word_left(&mut self, _: &k::WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.move_h(false, true, false);
        self.changed(window, cx);
    }

    fn on_word_right(&mut self, _: &k::WordRight, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.move_h(true, true, false);
        self.changed(window, cx);
    }

    fn on_select_word_left(&mut self, _: &k::SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.move_h(false, true, true);
        self.changed(window, cx);
    }

    fn on_select_word_right(&mut self, _: &k::SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.move_h(true, true, true);
        self.changed(window, cx);
    }

    fn on_line_start(&mut self, _: &k::LineStart, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.line_edge(false, false);
        self.changed(window, cx);
    }

    fn on_line_end(&mut self, _: &k::LineEnd, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.line_edge(true, false);
        self.changed(window, cx);
    }

    fn on_select_line_start(&mut self, _: &k::SelectLineStart, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.line_edge(false, true);
        self.changed(window, cx);
    }

    fn on_select_line_end(&mut self, _: &k::SelectLineEnd, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.goal_x = None;
        self.line_edge(true, true);
        self.changed(window, cx);
    }

    fn on_page_up(&mut self, _: &k::PageUp, window: &mut Window, cx: &mut Context<Self>) { self.page_key(false, false, window, cx) }
    fn on_page_down(&mut self, _: &k::PageDown, window: &mut Window, cx: &mut Context<Self>) { self.page_key(true, false, window, cx) }
    fn on_select_page_up(&mut self, _: &k::SelectPageUp, window: &mut Window, cx: &mut Context<Self>) { self.page_key(false, true, window, cx) }
    fn on_select_page_down(&mut self, _: &k::SelectPageDown, window: &mut Window, cx: &mut Context<Self>) { self.page_key(true, true, window, cx) }

    fn page_key(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) { return }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.core.clear_block_sel();
        let vp = self.list.viewport_bounds();
        let h = self.core.sel.head;
        let caret = self.cache.borrow().get(&h.block).map(|l| {
            let p = if self.caret_row_end == Some((h.block, h.offset)) { l.position_at_row_end(h.offset) } else { l.position_for(h.offset) };
            point(p.x, p.y + px(4.))
        }).filter(|p| vp.contains(p));
        let x = self.goal_x.or(caret.map(|p| p.x)).unwrap_or(vp.left());
        let at = point(x, caret.map_or(if down { vp.top() + px(8.) } else { vp.bottom() - px(8.) }, |p| p.y));
        let before = self.list.scroll_px_offset_for_scrollbar().y;
        let step = (vp.size.height - px(48.)).max(px(48.));
        self.restore_top = None;
        self.list.scroll_by(if down { step } else { -step });
        cx.notify();
        cx.on_next_frame(window, move |_, window, cx| cx.on_next_frame(window, move |e, window, cx| e.page_land(down, extend, at, before, window, cx)));
    }

    fn page_land(&mut self, down: bool, extend: bool, at: Point<Pixels>, before: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let moved = (self.list.scroll_px_offset_for_scrollbar().y - before).abs() >= px(1.);
        let p = if moved { self.pos_at(at) } else { None };
        match p {
            Some((p, row_end)) => {
                self.set_caret(p, extend);
                self.caret_row_end = row_end.then_some((p.block, p.offset));
                self.goal_x = Some(at.x);
            }
            None if down => {
                let Some(id) = self.core.units().last().map(|u| u.id) else { return };
                let len = self.core.len_of(id);
                self.set_caret(Pos::new(id, len), extend);
                self.goal_x = None;
            }
            None => {
                self.set_caret(Pos::new(TITLE, 0), extend);
                self.goal_x = None;
            }
        }
        self.changed(window, cx);
    }

    fn on_doc_start(&mut self, _: &k::DocStart, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.core.clear_block_sel();
        self.goal_x = None;
        self.set_caret(Pos::new(TITLE, 0), false);
        self.changed(window, cx);
    }

    fn on_doc_end(&mut self, _: &k::DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.core.clear_block_sel();
        self.goal_x = None;
        if let Some(u) = self.core.units().last() {
            let len = self.core.len_of(u.id);
            self.set_caret(Pos::new(u.id, len), false);
        }
        self.changed(window, cx);
    }

    fn on_select_to_doc_start(&mut self, _: &k::SelectToDocStart, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.core.block_sel_to_edge(false);
        self.toolbar_hidden = false;
        self.changed(window, cx);
    }

    fn on_select_to_doc_end(&mut self, _: &k::SelectToDocEnd, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.core.block_sel_to_edge(true);
        self.toolbar_hidden = false;
        self.changed(window, cx);
    }

    fn on_backspace(&mut self, _: &k::Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else if self.core.has_extra_cursors() {
            self.core.backspace();
        } else {
            self.sync_typing();
            if !self.core.unpair_backspace() {
                self.core.backspace();
            }
            self.vim.note_inserted_key(fdl_core::editor::vim::InsertKey::Backspace);
        }
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn on_delete(&mut self, _: &k::Delete, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.delete_forward();
        }
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn on_delete_word_back(&mut self, _: &k::DeleteWordBack, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.backspace_to_title = crate::settings::prefs().backspace_to_title;
            self.core.delete_word_back();
        }
        self.changed(window, cx);
    }

    fn on_delete_word_forward(&mut self, _: &k::DeleteWordForward, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.delete_word_forward();
        }
        self.changed(window, cx);
    }

    fn on_delete_to_line_start(&mut self, _: &k::DeleteToLineStart, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.backspace_to_title = crate::settings::prefs().backspace_to_title;
            self.core.delete_to_start();
        }
        self.changed(window, cx);
    }

    fn on_enter(&mut self, _: &k::Enter, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Enter, window, cx) {
            return;
        }
        if self.cropping() {
            return self.save_crop(true, window, cx);
        }
        if let Some(id) = self.md_preview_held_id() {
            return self.enter_code_preview(id, window, cx);
        }
        if self.core.in_block_mode() {
            self.core.enter_from_block_sel();
        } else if self.core.has_extra_cursors() {
            self.core.enter();
        } else if self.core.is_code(self.core.sel.head.block) && self.core.sel.is_collapsed() {
            let h = self.core.sel.head;
            let text = self.core.text_of(h.block).map(|t| t.text.clone()).unwrap_or_default();
            let line_start = text[..h.offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let indent: String = text[line_start..h.offset].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            self.core.break_coalescing();
            self.core.insert_text(&format!("\n{indent}"));
            self.vim.note_inserted_text(&format!("\n{indent}"));
            self.core.break_coalescing();
        } else {
            self.sync_typing();
            if let Some(p) = self.core.markdown_display_equation() {
                self.vim.note_inserted_key(fdl_core::editor::vim::InsertKey::Enter);
                self.changed(window, cx);
                return self.open_equation_editor(p, window, cx);
            }
            if !self.core.markdown_enter_shortcut() { self.core.enter(); }
            self.vim.note_inserted_key(fdl_core::editor::vim::InsertKey::Enter);
        }
        self.changed(window, cx);
    }

    fn on_soft_break(&mut self, _: &k::SoftBreak, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() || self.core.sel.head.block == TITLE || self.md_preview_held() {
            return;
        }
        self.core.break_coalescing();
        self.core.insert_text("\n");
        self.core.break_coalescing();
        self.changed(window, cx);
    }

    fn on_toggle_todo(&mut self, _: &k::ToggleTodo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        for id in self.core.selected_blocks() {
            if matches!(self.core.kind_of(id), Some(BlockKind::Todo { .. })) {
                self.core.toggle_todo(id);
            }
        }
        self.changed(window, cx);
    }

    pub fn indent_all_paragraphs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let n = self.core.indent_all_paragraphs();
        if n > 0 {
            self.changed_preserving_viewport(window, cx);
            let msg = crate::localized_count!(n, "已为 {} 段正文添加首行缩进", "Indented {} paragraph", "Indented {} paragraphs", n);
            self.toast_kind(crate::editor_ui::ToastKind::Success, &msg, cx);
        } else if self.core.para_indent_count() > 0 {
            self.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::tr("所有正文段落已有首行缩进", "All paragraphs are already indented"), cx);
        } else {
            self.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::tr("文档中没有可缩进的正文段落", "No paragraphs to indent in this document"), cx);
        }
    }

    fn on_tab(&mut self, _: &k::Tab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        if !self.core.in_block_mode() && self.core.is_code(self.core.sel.head.block) {
            self.sync_typing();
            let unit = self.core.typing.indent();
            self.core.insert_text(unit);
        } else if self.core.in_block_mode() || !self.core.cell_step(true) {
            self.core.indent();
        }
        self.changed(window, cx);
    }

    fn on_shift_tab(&mut self, _: &k::ShiftTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        if !self.core.in_block_mode() && self.core.is_code(self.core.sel.head.block) {
            self.sync_typing();
            let w = if self.core.typing.code_indent == 2 { 2 } else { 4 };
            let h = self.core.sel.head;
            let text = self.core.text_of(h.block).map(|t| t.text.clone()).unwrap_or_default();
            let ls = text[..h.offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let n = if text[ls..].starts_with('\t') { 1 } else { text[ls..].chars().take(w).take_while(|c| *c == ' ').count() };
            if n > 0 {
                self.core.checkpoint(core::EditKind::Other);
                self.core.clear_extra_cursors();
                self.core.text_mut(h.block).unwrap().replace(ls..ls + n, &RichText::default());
                self.core.sel = Selection::caret(Pos::new(h.block, h.offset.saturating_sub(n).max(ls)));
            }
        } else if self.core.in_block_mode() || !self.core.cell_step(false) {
            self.core.outdent();
        }
        self.changed(window, cx);
    }

    fn has_inline_popup(&self) -> bool {
        self.cd.dialog.is_some() || self.rm.panel.is_some() || self.btn.panel.is_some()
    }

    fn close_inline_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cd.dialog.is_some() {
            self.close_countdown(window, cx);
        } else if self.rm.panel.is_some() {
            self.close_reminder(window, cx);
        } else if self.btn.panel.is_some() {
            self.button_escape(window, cx);
        }
    }

    fn has_comment_overlay(&self) -> bool {
        self.cm.menu.is_some()
            || self.cm.reacting.is_some()
            || self.cm.draft.is_some()
            || self.cm.editing.is_some()
            || self.cm.active.is_some()
            || self.cm.history
    }

    fn close_comment_overlay(&mut self, cx: &mut Context<Self>) {
        if self.cm.menu.is_some() {
            self.cm.menu = None;
        } else if self.cm.reacting.is_some() {
            self.cm.reacting = None;
        } else if self.cm.draft.is_some() || self.cm.editing.is_some() {
            self.cm.draft = None;
            self.cm.editing = None;
        } else if self.cm.active.is_some() {
            self.cm.active = None;
        } else if self.cm.history {
            self.cm.history = false;
        }
        cx.notify();
    }

    fn escape_state(&self) -> EditorEscapeState {
        let has_selection = !self.core.sel.is_collapsed();
        let composing = self.core.is_composing();
        let vim_enabled = self.vim_enabled();
        let vim_transient = vim_enabled
            && (composing
                || self.marked.is_some()
                || self.vim.flash.active
                || self.vim.mode != fdl_core::editor::vim::VimMode::Normal
                || has_selection
                || self.vim.pending_op.is_some()
                || self.vim.pending_prefix.is_some()
                || self.vim.count.is_some());
        EditorEscapeState {
            menu_holds_keys: self.menu_holds_keys(),
            history_or_preview: self.preview || self.history_drawer,
            lightbox: self.has_lightbox(),
            board_block_open: self.board_block_open(),
            table_block_open: self.table_block_open(),
            cropping: self.cropping(),
            inline_popup: self.has_inline_popup(),
            mention: self.mention.is_some(),
            slash_or_menu: self.slash.is_some()
                || self.menu.is_some()
                || self.custom_pick.is_some()
                || self.spell.menu.is_some()
                || self.link_ui.card.is_some(),
            find: self.find.is_some(),
            comment_overlay: self.has_comment_overlay(),
            cell_sel: self.core.cell_sel.is_some(),
            block_mode: self.core.in_block_mode(),
            vim_enabled,
            vim_transient,
            composing,
            has_selection,
            focus_mode: self.focus_mode,
            md_code_previewable: self.md_preview_escape_target().is_some(),
        }
    }

    pub fn dismiss_transient(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.board_file
            && let Some(bv) = self.board_view()
            && bv.update(cx, |v, cx| crate::board::keys::dismiss_transient(v, window, cx))
        {
            return true;
        }
        if self.table_file && self.dismiss_table_transient(window, cx) {
            return true;
        }
        if self.has_lightbox() {
            self.close_lightbox(window, cx);
            return true;
        }
        if self.board_block_open() {
            if let Some(bv) = self.board_view()
                && bv.update(cx, |v, cx| crate::board::keys::dismiss_transient(v, window, cx))
            {
                return true;
            }
            self.close_open_board(window, cx);
            return true;
        }
        if self.dismiss_table_transient(window, cx) {
            return true;
        }
        if self.table_block_open() {
            self.close_open_table(window, cx);
            return true;
        }
        if self.cropping() {
            self.cancel_crop(cx);
            return true;
        }
        if self.has_inline_popup() {
            self.close_inline_popup(window, cx);
            return true;
        }
        if self.ai_rewrite.read(cx).is_open() {
            self.ai_rewrite.update(cx, |p, cx| p.close(cx));
            return true;
        }
        if self.mention.is_some() {
            self.mention = None;
            cx.notify();
            return true;
        }
        if self.slash.is_some()
            || self.menu.is_some()
            || self.custom_pick.is_some()
            || self.spell.menu.is_some()
            || self.link_ui.card.is_some()
        {
            self.slash = None;
            self.menu = None;
            self.custom_pick = None;
            self.spell.menu = None;
            self.hide_link_card(cx);
            cx.notify();
            return true;
        }
        if self.format_painter.take().is_some() {
            cx.notify();
            return true;
        }
        if self.find.is_some() {
            self.close_find(window, cx);
            return true;
        }
        if self.has_comment_overlay() {
            self.close_comment_overlay(cx);
            return true;
        }
        if self.core.clear_extra_cursors() {
            cx.notify();
            return true;
        }
        false
    }

    fn on_escape(&mut self, _: &k::Escape, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            cx.propagate();
            return;
        }
        let keep_md_preview = self.md_preview_held();
        let step = resolve_editor_escape_with_pro(
            self.escape_state(),
            self.ai_rewrite.read(cx).is_open(),
            self.format_painter.is_some(),
            self.core.has_extra_cursors(),
        );
        let action = match step {
            EditorEscapeStep::CloseAiRewrite => {
                self.ai_rewrite.update(cx, |p, cx| p.close(cx));
                return;
            }
            EditorEscapeStep::CancelFormatPainter => {
                self.format_painter = None;
                self.toolbar_hidden = true;
                self.changed_preserving_viewport(window, cx);
                return;
            }
            EditorEscapeStep::ClearExtraCursors => {
                self.core.clear_extra_cursors();
                self.toolbar_hidden = true;
                let intent = escape_step_scroll_intent(step, keep_md_preview, self.md_preview_held());
                self.changed_with_scroll(intent, window, cx);
                return;
            }
            EditorEscapeStep::Base(action) => action,
        };
        match action {
            EditorEscapeAction::CloseMenu => {
                self.menu = None;
                return cx.notify();
            }
            EditorEscapeAction::HistoryEscape => {
                cx.emit(EditorEvent::HistoryEscape);
                return;
            }
            EditorEscapeAction::CloseLightbox => {
                self.close_lightbox(window, cx);
                return;
            }
            EditorEscapeAction::CloseBoardBlock => {
                if let Some(bv) = self.board_view()
                    && bv.update(cx, |v, cx| crate::board::keys::dismiss_transient(v, window, cx))
                {
                    return;
                }
                self.close_open_board(window, cx);
                return;
            }
            EditorEscapeAction::CloseTableBlock => {
                if self.dismiss_table_transient(window, cx) {
                    return;
                }
                self.close_open_table(window, cx);
                return;
            }
            EditorEscapeAction::CancelCrop => {
                return self.cancel_crop(cx);
            }
            EditorEscapeAction::CloseInlinePopup => {
                self.close_inline_popup(window, cx);
                return;
            }
            EditorEscapeAction::CloseMention => {
                self.mention = None;
            }
            EditorEscapeAction::CloseSlashOrMenu => {
                self.slash = None;
                self.menu = None;
                self.custom_pick = None;
                self.spell.menu = None;
                self.hide_link_card(cx);
            }
            EditorEscapeAction::CloseFind => {
                return self.close_find(window, cx);
            }
            EditorEscapeAction::CloseCommentOverlay => {
                self.close_comment_overlay(cx);
                return;
            }
            EditorEscapeAction::ClearCellSel => {
                self.core.cell_sel = None;
            }
            EditorEscapeAction::ClearBlockSel => {
                self.core.clear_block_sel();
            }
            EditorEscapeAction::VimNormal => {
                if self.core.is_composing() {
                    self.cancel_marked();
                } else {
                    self.discard_marked();
                }
                self.vim.flash = Default::default();
                self.vim.enter_normal(&mut self.core);
                self.time_which_key(cx);
            }
            EditorEscapeAction::CancelComposing => {
                self.cancel_marked();
            }
            EditorEscapeAction::CollapseSelection => {
                self.core.sel = Selection::caret(self.core.sel.head);
            }
            EditorEscapeAction::LeaveFocus => {
                cx.emit(EditorEvent::FocusEscape);
                return;
            }
            EditorEscapeAction::HoldMarkdownPreview => {
                if let Some(id) = self.md_preview_escape_target() {
                    self.finish_marked();
                    self.dismiss_mark_bar();
                    self.slash = None;
                    if !self.core.sel.is_collapsed() {
                        self.core.sel = Selection::caret(self.core.sel.head);
                    }
                    self.md_preview_hold = Some(id);
                }
            }
            EditorEscapeAction::DismissDoc => {
                if self.dismiss_table_transient(window, cx) {
                    return;
                }
                cx.emit(EditorEvent::Dismiss);
                return;
            }
        }
        self.toolbar_hidden = true;
        let intent = escape_scroll_intent(action, keep_md_preview, self.md_preview_held());
        self.changed_with_scroll(intent, window, cx);
    }

    fn on_select_all(&mut self, _: &k::SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        if self.cropping() {
            self.save_crop(false, window, cx);
        }
        self.slash = None;
        self.core.select_all();
        self.toolbar_hidden = false;
        self.changed(window, cx);
    }

    pub(super) fn accessible_selection(&self) -> Option<String> {
        if self.core.in_block_mode() || self.core.cell_sel.is_some() {
            return self.core.copied().map(|(text, _)| text);
        }
        if self.core.sel.is_collapsed() && !self.core.has_extra_cursors() {
            return None;
        }
        Some(self.core.selected_text())
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((text, blocks)) = self.core.copied() else { return false };
        let doc = Document { blocks, ..Default::default() };
        cx.write_to_clipboard(crate::clipboard::copied_in(text, docxml::serialize(&doc), &doc.blocks, self.doc_dir.as_deref()));
        true
    }

    pub(super) fn copy_image(&mut self, id: BlockId, cx: &mut Context<Self>) -> bool {
        let Some(b) = self.core.block(id).cloned() else { return false };
        let doc = Document { blocks: vec![b], ..Default::default() };
        let (text, xml) = (doc.plain_text(), docxml::serialize(&doc));
        if let Some(f) = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().as_mut() {
            *f = crate::clipboard::FakeClipboard { text: xml, ..Default::default() };
            return true;
        }
        cx.write_to_clipboard(crate::clipboard::copied_in(text, xml, &doc.blocks, self.doc_dir.as_deref()));
        true
    }

    pub fn copy_markdown(&mut self, cx: &mut Context<Self>) {
        let cells = self.core.cell_sel.is_some();
        let whole = !cells && !self.core.in_block_mode() && self.core.sel.is_collapsed();
        let committed = whole.then(|| self.core.committed_doc());
        let blocks = if cells { self.core.selected_cells_content() } else if let Some(d) = &committed { d.blocks.clone() } else { self.core.selected_blocks_content() };
        let title = committed.as_ref().filter(|_| !self.markdown).map(|d| d.title.plain_text());
        let text = crate::markdown::clipboard(title.as_deref(), &blocks, &crate::store::Store::active_dir());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn on_copy_markdown(&mut self, _: &k::CopyMarkdown, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.copy_markdown(cx);
        }
    }

    fn on_space_cjk(&mut self, _: &k::SpaceCjk, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.read_only { return; }
        let n = self.core.space_document();
        if n == 0 { return self.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::tr("空格都已加好", "Spacing is already right"), cx); }
        self.toast_kind(crate::editor_ui::ToastKind::Success, &crate::localized_count!(n, "已加 {} 个空格", "Added {} space", "Added {} spaces", n), cx);
        self.changed_preserving_viewport(window, cx);
    }

    fn format_json(&mut self, format: JsonFormat, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.read_only || self.marked_range().is_some() { return; }
        use crate::editor_ui::ToastKind;
        use crate::settings::tr;
        let whole = self.core.sel.is_collapsed();
        match self.core.format_json_selection(format) {
            Ok(true) => {
                if whole { self.core.sel = Selection::caret(self.core.ordered().0); }
                self.changed(window, cx)
            }
            Ok(false) => {},
            Err(JsonFormatError::Selection) => self.toast_kind(ToastKind::Info,
                tr("请选中正文或同一代码块中的纯文本 JSON", "Select plain-text JSON in the document body or within one code block"), cx),
            Err(JsonFormatError::Syntax(e)) if whole => self.toast_kind(ToastKind::Error, &crate::localized_format!(
                "JSON 格式有误（第 {} 行，第 {} 列）", "Invalid JSON (line {}, column {})", e.line(), e.column().max(1)), cx),
            Err(JsonFormatError::Syntax(e)) => self.toast_kind(ToastKind::Error, &crate::localized_format!(
                "JSON 格式有误（选区内第 {} 行，第 {} 列）", "Invalid JSON (line {}, column {} in the selection)", e.line(), e.column().max(1)), cx),
            Err(JsonFormatError::OutputTooLarge) => self.toast_kind(ToastKind::Error,
                tr("格式化后的 JSON 缩进过多", "The formatted JSON would contain too much indentation"), cx),
        }
    }

    fn on_copy(&mut self, _: &k::Copy, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        if self.copy_card_words(cx) { return }
        self.copy_selection(cx);
    }

    fn on_cut(&mut self, _: &k::Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() || !self.copy_selection(cx) {
            return;
        }
        self.finish_marked();
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else if self.core.caret_on_atomic() {
            self.core.backspace();
        } else {
            self.core.delete_selection();
        }
        self.changed(window, cx);
    }

    fn on_paste(&mut self, _: &k::Paste, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_with(false, crate::settings::prefs().paste_plain, window, cx);
    }

    fn on_paste_plain(&mut self, _: &k::PastePlain, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_with(true, false, window, cx);
    }

    fn code_paste_detect_target(&self, target: BlockId) -> Option<BlockId> {
        code_paste_detect_target_in(&self.core, &self.explicit_code_lang, target)
    }

    fn maybe_autodetect_code_lang(&mut self, target: Option<BlockId>, hint: Option<String>) {
        autodetect_code_lang_in(&mut self.core, target, hint);
    }

    fn paste_with(&mut self, plain: bool, text_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.finish_marked();
        let fake = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().clone();
        let item = if fake.is_some() { None } else { cx.read_from_clipboard() };
        let (text, meta, image) = match (&fake, &item) {
            (Some(f), _) => (Some(f.text.clone()), None, (!f.images.is_empty()).then(|| f.images.iter().collect::<Vec<_>>())),
            (None, Some(item)) => {
                let s = item.entries().iter().find_map(|e| match e {
                    ClipboardEntry::String(s) => Some(s),
                    _ => None,
                });
                let images: Vec<_> = item.entries().iter().filter_map(|e| match e {
                    ClipboardEntry::Image(img) => Some(img),
                    _ => None,
                }).collect();
                let image = (!images.is_empty()).then_some(images);
                (s.map(|s| s.text().clone()), s.and_then(|s| s.metadata_json::<String>()), image)
            }
            (None, None) => return,
        };
        let file_refs = item.as_ref().and_then(|item| item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
            _ => None,
        }));
        let originals = file_refs.is_some_and(|f| !f.is_empty() && f.iter().all(|p| super::image::is_local_image_file(p)));
        let over_blocks = self.core.in_block_mode();
        if !over_blocks && self.core.has_extra_cursors() {
            if let Some(s) = text.filter(|s| !s.is_empty()) {
                self.core.paste_text(&s);
                self.slash = None;
                self.changed(window, cx);
            }
            return;
        }
        if over_blocks {
            self.core.begin_group();
            self.core.paste_over_block_sel();
        }
        let target = self.core.paste_target_block();
        let rich_target = target != TITLE && !self.core.is_code(target);
        let code_detect_target = self.code_paste_detect_target(target);
        let grouped = over_blocks || code_detect_target.is_some();
        if !over_blocks && code_detect_target.is_some() {
            self.core.begin_group();
        }
        let gen_before = self.core.generation;
        let md = self.markdown;
        let keep = |b: Vec<Block>| if md { crate::markdown::keepable(b) } else { b };
        let internal = meta.and_then(|xml| docxml::parse(&xml).ok()).map(|d| keep(d.blocks)).filter(|b| !b.is_empty());
        let internal_code_lang = code_detect_target.and_then(|_| {
            internal.as_ref().and_then(|bs| match bs.as_slice() {
                [one] => match &one.kind {
                    BlockKind::Code { lang, .. } if !lang.trim().is_empty() && !lang.eq_ignore_ascii_case(fdl_core::lang::PLAIN) => Some(lang.clone()),
                    _ => None,
                },
                _ => None,
            })
        });
        let plain = plain || (text_only && internal.is_none() && image.is_none() && file_refs.is_none_or(|f| f.is_empty()));
        let code_html_lang = if code_detect_target.is_some() && !plain && internal.is_none() {
            let raw_html = match &fake {
                Some(f) => f.html.clone(),
                None => crate::clipboard::clipboard_html(item.as_ref()),
            };
            raw_html.as_deref().and_then(crate::paste::html_code_lang)
        } else {
            None
        };
        if !plain && !md && rich_target && internal.is_none() && let Some(mut bd) = text.as_deref().and_then(crate::whiteboard::Board::from_clipboard) {
            crate::board::tools::image::store_inline_files(&mut bd.files, None);
            self.core.paste_blocks(vec![Block::new(BlockKind::Board(std::sync::Arc::new(bd)), RichText::default()), Block::text("")]);
            self.slash = None;
            return self.changed(window, cx);
        }
        let html = match &fake {
            Some(f) => f.html.clone(),
            None if !plain && internal.is_none() && rich_target => crate::clipboard::clipboard_html(item.as_ref()),
            None => None,
        };
        let html = html.filter(|_| !plain && rich_target).map(|h| {
            let mut b = keep(crate::paste::html_to_blocks(&h));
            super::image::localize_pasted_images(&mut b);
            b
        });
        let html = if plain || !rich_target { None } else { crate::paste::rich_paste(html, text.as_deref(), image.is_some()).map(keep).filter(|b| !b.is_empty()) };
        let restates = |b: &Vec<Block>| match (b.as_slice(), &text) {
            ([one], Some(t)) => {
                matches!(one.kind, BlockKind::Text)
                    && one.children.is_empty()
                    && one.text.text == t.trim()
                    && one.text.spans().all(|(_, m)| m.link.as_deref().is_none_or(|l| l == t.trim()) && Marks { link: None, ..m.clone() } == Marks::default())
            }
            _ => false,
        };
        if plain {
            if let Some(s) = text.filter(|s| !s.is_empty()) {
                self.core.paste_text(&s);
            }
        } else if let Some(b) = internal {
            self.core.paste_blocks(b);
        } else if let Some(svg) = text.as_deref().filter(|t| rich_target && super::image::is_svg_text(t)) {
            match super::image::image_block_from(svg.trim().as_bytes(), "svg") {
                Ok(mut b) => { self.size_new_image(&mut b); self.core.paste_blocks(vec![b, Block::text("")]) }
                Err(msg) => self.toast(msg, cx),
            }
        } else if let Some(files) = file_refs.filter(|f| rich_target && !f.is_empty() && !f.iter().all(|p| super::image::is_local_image_file(p))) {
            let files = files.to_vec();
            self.slash = None;
            if over_blocks { self.core.end_group(); }
            return self.paste_files(&files, window, cx);
        } else if let Some(b) = html.filter(|b| !restates(b)) {
            let remote = super::image::pasted_remote(&b);
            if fake.is_none() { super::image::note_pasted_page(&remote, crate::clipboard::clipboard_source_url(item.as_ref())); }
            self.core.paste_blocks(b);
            self.adopt_pasted(remote, cx);
        } else if let Some(images) = image.filter(|_| rich_target && !originals) {
            let mut blocks = Vec::new();
            for img in images {
                match super::image::clipboard_image_data(img).and_then(|(bytes, ext)| super::image::image_block_from(&bytes, ext)) {
                    Ok(mut b) => { self.size_new_image(&mut b); blocks.push(b) }
                    Err(msg) => self.toast(msg, cx),
                }
            }
            if !blocks.is_empty() {
                let mut blocks = self.gallery(blocks, Some(self.core.sel.head.block));
                blocks.push(Block::text(""));
                self.core.paste_blocks(blocks);
            }
        } else {
            let files = if !rich_target {
                None
            } else if let Some(paths) = file_refs.filter(|paths| !paths.is_empty()) {
                paths.iter().all(|p| super::image::is_local_image_file(p)).then(|| paths.to_vec())
            } else {
                text.as_deref().and_then(|s| {
                    s.lines().map(str::trim).filter(|line| !line.is_empty())
                        .map(super::image::local_image_path).collect::<Option<Vec<_>>>()
                }).filter(|paths| !paths.is_empty())
            };
            if let Some(files) = files {
                let mut blocks = Vec::new();
                for file in files {
                    match super::image::image_block_from_file(&file) {
                        Ok(mut b) => { self.size_new_image(&mut b); blocks.push(b) }
                        Err(msg) => self.toast(msg, cx),
                    }
                }
                if !blocks.is_empty() {
                    let mut blocks = self.gallery(blocks, Some(self.core.sel.head.block));
                    blocks.push(Block::text(""));
                    self.core.paste_blocks(blocks);
                }
            } else if let Some(s) = text.filter(|s| !s.is_empty()) {
                self.core.paste_markdown(&s);
            }
        }
        if self.core.generation != gen_before {
            self.maybe_autodetect_code_lang(code_detect_target, internal_code_lang.or(code_html_lang));
        }
        if grouped { self.core.end_group(); }
        if let Some(msg) = self.core.notice.take() {
            self.toast(msg, cx);
        }
        self.slash = None;
        self.changed(window, cx);
    }

    pub(super) fn on_undo(&mut self, _: &k::Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.undo_comment_delete(window, cx) {
            return;
        }
        if !self.guard(window, cx) {
            return;
        }
        self.cancel_crop(cx);
        self.slash = None;
        let snap = snapshot_caret(&self.core);
        let explicit_before = snapshot_explicit_code_langs(&self.core, &self.explicit_code_lang);
        self.core.undo();
        prune_explicit_code_langs(&self.core, &mut self.explicit_code_lang, &explicit_before);
        self.sync_marked();
        if self.vim_enabled() { self.vim.after_undo(&mut self.core); }
        let intent = history_scroll_intent(&snap, &self.core);
        self.changed_with_scroll(intent, window, cx);
    }

    fn on_redo(&mut self, _: &k::Redo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.cancel_crop(cx);
        self.slash = None;
        let snap = snapshot_caret(&self.core);
        let explicit_before = snapshot_explicit_code_langs(&self.core, &self.explicit_code_lang);
        self.core.redo();
        prune_explicit_code_langs(&self.core, &mut self.explicit_code_lang, &explicit_before);
        self.sync_marked();
        if self.vim_enabled() { self.vim.after_undo(&mut self.core); }
        let intent = history_scroll_intent(&snap, &self.core);
        self.changed_with_scroll(intent, window, cx);
    }

    fn on_save(&mut self, _: &k::Save, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.core.break_coalescing();
        cx.emit(EditorEvent::Save);
    }

    fn on_add_comment(&mut self, _: &k::AddComment, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) { self.start_comment(window, cx); }
    }

    fn on_bold(&mut self, _: &k::Bold, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Bold, window, cx);
        }
    }

    fn on_italic(&mut self, _: &k::Italic, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Italic, window, cx);
        }
    }

    fn on_underline(&mut self, _: &k::Underline, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Underline, window, cx);
        }
    }

    fn on_strike(&mut self, _: &k::Strike, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Strike, window, cx);
        }
    }

    fn on_inline_code(&mut self, _: &k::InlineCode, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Code, window, cx);
        }
    }

    fn on_link(&mut self, _: &k::Link, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.link_from_selection(window, cx);
        }
    }

    fn on_insert_reminder(&mut self, _: &k::InsertReminder, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.insert_new_reminder(window, cx);
        }
    }

    pub(super) fn click_format_painter(&mut self, sticky: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        if sticky {
            if let Some(fp) = &mut self.format_painter {
                fp.sticky = true;
                self.menu = None;
                self.toolbar_hidden = true;
                self.toast_kind(
                    crate::editor_ui::ToastKind::Info,
                    pick_loc("Continuous format painter active (Esc to exit)", "已开启连续格式刷（按 Esc 退出）"),
                    cx,
                );
                cx.notify();
                return;
            }
        } else if self.format_painter.is_some() {
            self.format_painter = None;
            cx.notify();
            return;
        }
        let Some(fmt) = self.core.pick_format() else {
            return self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                pick_loc("No copyable formatting in selection", "当前选区没有可复制的格式"),
                cx,
            );
        };
        self.copied_format = Some(fmt.clone());
        store_shared_format(fmt.clone());
        self.format_painter = Some(FormatPainter { format: fmt, sticky });
        if sticky {
            self.menu = None;
            self.toolbar_hidden = true;
            self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                pick_loc("Continuous format painter active (Esc to exit)", "已开启连续格式刷（按 Esc 退出）"),
                cx,
            );
        } else {
            self.menu = None;
        }
        cx.notify();
    }

    pub(crate) fn cancel_format_painter(&mut self, cx: &mut Context<Self>) {
        if self.format_painter.take().is_some() {
            cx.notify();
        }
    }

    fn apply_format_painter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fp) = self.format_painter.clone() else { return };
        if self.read_only {
            self.format_painter = None;
            return;
        }
        let painted = self.core.paint_format(&fp.format);
        if !fp.sticky {
            self.format_painter = None;
        } else {
            self.toolbar_hidden = true;
        }
        if painted {
            self.changed(window, cx);
        } else {
            self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                crate::settings::tr("此块不支持应用文本格式", "Text formatting cannot be applied to this block"),
                cx,
            );
            cx.notify();
        }
    }

    fn on_copy_format(&mut self, _: &k::CopyFormat, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        if let Some(fmt) = self.core.pick_format() {
            self.copied_format = Some(fmt.clone());
            store_shared_format(fmt);
            self.toast_kind(crate::editor_ui::ToastKind::Success, crate::settings::tr("已复制格式", "Copied format"), cx);
        }
    }

    fn on_paste_format(&mut self, _: &k::PasteFormat, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let fmt = self
            .format_painter
            .as_ref()
            .map(|p| p.format.clone())
            .or_else(|| self.copied_format.clone())
            .or_else(load_shared_format);
        if let Some(fmt) = fmt {
            if self.core.paint_format(&fmt) {
                self.changed(window, cx);
            } else {
                self.toast_kind(
                    crate::editor_ui::ToastKind::Info,
                    crate::settings::tr("此块不支持应用文本格式", "Text formatting cannot be applied to this block"),
                    cx,
                );
            }
        }
    }

    fn on_select_next_occurrence(&mut self, _: &k::SelectNextOccurrence, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.md_preview_held() {
            return;
        }
        self.list_menu_key(ListKey::CloseAndPass, window, cx);
        self.finish_marked();
        if self.core.select_next_occurrence() {
            self.goal_x = None;
            self.toolbar_hidden = false;
            self.changed(window, cx);
        }
    }

    pub(super) fn open_ai_rewrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        self.menu = None;
        self.slash = None;
        self.format_painter = None;
        self.core.clear_extra_cursors();
        let viewport = self.list.viewport_bounds();
        let fallback = Bounds::new(
            point(viewport.left() + px(32.), viewport.top() + px(64.)),
            size(px(200.), px(28.)),
        );
        let anchor = if self.core.in_block_mode() {
            let ids = self.core.selected_blocks();
            ids.first().and_then(|id| self.block_bounds.borrow().get(id).copied()).unwrap_or(fallback)
        } else {
            let (s, e) = self.core.ordered();
            let cache = self.cache.borrow();
            let sp = cache.get(&s.block).map(|l| (l.position_for(s.offset), l.line_height));
            let ep = cache.get(&e.block).map(|l| (l.position_for(e.offset), l.line_height));
            match (sp, ep) {
                (Some((p0, h0)), Some((p1, h1))) => {
                    Bounds::from_corners(point(p0.x.min(p1.x), p0.y.min(p1.y)), point(p0.x.max(p1.x) + px(2.), (p0.y + h0).max(p1.y + h1)))
                }
                (Some((p0, h0)), None) | (None, Some((p0, h0))) => Bounds::new(p0, size(px(2.), h0)),
                (None, None) => self.block_bounds.borrow().get(&s.block).copied().unwrap_or(fallback),
            }
        };
        let opened = self.ai_rewrite.update(cx, |pop, cx| pop.open_for_core(&self.core, anchor, window, cx));
        if !opened {
            self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                pick_loc("Select text or place cursor in a paragraph to rewrite", "请先选中文字或将光标置于段落中"),
                cx,
            );
        }
        cx.notify();
    }

    fn on_ai_rewrite(&mut self, _: &k::AiRewrite, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.open_ai_rewrite(window, cx);
        }
    }

    fn on_annotate(&mut self, _: &k::Annotate, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.menu = None;
            self.toggle_last_annotation(window, cx);
        }
    }

    fn on_apply_last_color(&mut self, _: &k::ApplyLastColor, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            let (t, b) = last_color();
            self.apply_color(Some(t), Some(b), window, cx);
        }
    }

    fn preset_key(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) { self.apply_color_preset(i, window, cx); }
    }

    pub fn apply_color_preset(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = crate::settings::prefs().color_presets.get(i).cloned() else { return };
        self.apply_color(Some(c.text.map(ColorName)), Some(c.bg.map(ColorName)), window, cx);
    }

    fn turn_key(&mut self, kind: BlockKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.turn(kind, true, window, cx);
        }
    }

    fn on_turn_text(&mut self, _: &k::TurnText, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Text, w, cx)
    }
    fn on_turn_h1(&mut self, _: &k::TurnH1, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(1), w, cx)
    }
    fn on_turn_h2(&mut self, _: &k::TurnH2, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(2), w, cx)
    }
    fn on_turn_h3(&mut self, _: &k::TurnH3, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(3), w, cx)
    }
    fn on_turn_h4(&mut self, _: &k::TurnH4, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(4), w, cx)
    }
    fn on_turn_h5(&mut self, _: &k::TurnH5, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(5), w, cx)
    }
    fn on_turn_h6(&mut self, _: &k::TurnH6, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(6), w, cx)
    }
    fn on_turn_h7(&mut self, _: &k::TurnH7, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(7), w, cx)
    }
    fn on_turn_h8(&mut self, _: &k::TurnH8, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(8), w, cx)
    }
    fn on_turn_h9(&mut self, _: &k::TurnH9, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(9), w, cx)
    }
    fn on_turn_ordered(&mut self, _: &k::TurnOrdered, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Ordered { seq: None }, w, cx)
    }
    fn on_turn_bullet(&mut self, _: &k::TurnBullet, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Bullet, w, cx)
    }
    fn on_turn_todo(&mut self, _: &k::TurnTodo, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Todo { done: false }, w, cx)
    }
    fn on_turn_code(&mut self, _: &k::TurnCode, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::code_block("Plain Text"), w, cx)
    }
    fn on_turn_quote(&mut self, _: &k::TurnQuote, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Quote, w, cx)
    }

    fn on_insert_divider(&mut self, _: &k::InsertDivider, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.core.clear_block_sel();
            self.run_slash(SlashKind::Divider, window, cx);
        }
    }

    fn on_insert_table(&mut self, _: &k::InsertTable, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.core.clear_block_sel();
            self.run_slash(SlashKind::Table, window, cx);
        }
    }

    fn on_align_left(&mut self, _: &k::AlignLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Left, window, cx);
        }
    }

    fn on_align_center(&mut self, _: &k::AlignCenter, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Center, window, cx);
        }
    }

    fn on_align_right(&mut self, _: &k::AlignRight, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Right, window, cx);
        }
    }

    fn on_align_justify(&mut self, _: &k::AlignJustify, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Justify, window, cx);
        }
    }

    fn move_block_by(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.core.selected_blocks();
        let (Some(first), Some(last)) = (ids.first().copied(), ids.last().copied()) else { return };
        let Some(path) = core::find_path(&self.core.doc.blocks, if down { last } else { first }) else { return };
        let siblings: Vec<BlockId> = match core::parent_path(&path) {
            None => self.core.doc.blocks.iter().map(|b| b.id).collect(),
            Some(pp) => match core::block_at(&self.core.doc.blocks, pp) {
                Some(p) => match (&p.kind, path.last()) {
                    (BlockKind::Table(t), Some(core::Seg::Cell(r, c, _))) => t.rows[*r][*c].blocks.iter().map(|b| b.id).collect(),
                    _ => p.children.iter().map(|b| b.id).collect(),
                },
                None => return,
            },
        };
        let Some(i) = siblings.iter().position(|x| *x == if down { last } else { first }) else { return };
        let other = if down { siblings.get(i + 1).copied() } else { i.checked_sub(1).map(|k| siblings[k]) };
        if let Some(o) = other {
            self.core.move_block(o, if down { first } else { last }, !down);
        }
        self.changed(window, cx);
    }

    fn on_move_block_up(&mut self, _: &k::MoveBlockUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.move_block_by(false, window, cx);
        }
    }

    fn on_move_block_down(&mut self, _: &k::MoveBlockDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.move_block_by(true, window, cx);
        }
    }

    pub fn register_actions(&self, d: Div, cx: &mut Context<Self>) -> Div {
        d.on_action(guard(cx, Self::on_move_left))
            .on_action(guard(cx, Self::on_move_right))
            .on_action(guard(cx, Self::on_move_up))
            .on_action(guard(cx, Self::on_move_down))
            .on_action(guard(cx, Self::on_select_left))
            .on_action(guard(cx, Self::on_select_right))
            .on_action(guard(cx, Self::on_select_up))
            .on_action(guard(cx, Self::on_select_down))
            .on_action(guard(cx, Self::on_word_left))
            .on_action(guard(cx, Self::on_word_right))
            .on_action(guard(cx, Self::on_select_word_left))
            .on_action(guard(cx, Self::on_select_word_right))
            .on_action(guard(cx, Self::on_line_start))
            .on_action(guard(cx, Self::on_line_end))
            .on_action(guard(cx, Self::on_select_line_start))
            .on_action(guard(cx, Self::on_select_line_end))
            .on_action(guard(cx, Self::on_doc_start))
            .on_action(guard(cx, Self::on_page_up))
            .on_action(guard(cx, Self::on_page_down))
            .on_action(guard(cx, Self::on_select_page_up))
            .on_action(guard(cx, Self::on_select_page_down))
            .on_action(guard(cx, Self::on_doc_end))
            .on_action(guard(cx, Self::on_select_to_doc_start))
            .on_action(guard(cx, Self::on_select_to_doc_end))
            .on_action(guard(cx, |e, _: &k::VimCtrlR, w, cx| e.vim_ctrl('r', w, cx)))
            .on_action(guard(cx, |e, _: &k::VimCtrlD, w, cx| e.vim_ctrl('d', w, cx)))
            .on_action(guard(cx, |e, _: &k::VimCtrlU, w, cx| e.vim_ctrl('u', w, cx)))
            .on_action(guard(cx, |e, _: &k::VimCtrlO, w, cx| e.vim_ctrl('o', w, cx)))
            .on_action(guard(cx, |e, _: &k::VimCtrlI, w, cx| {
                if !cfg!(target_os = "macos") && e.vim_in_visual() { e.on_italic(&k::Italic, w, cx) } else { e.vim_ctrl('i', w, cx) }
            }))
            .on_action(guard(cx, Self::on_backspace))
            .on_action(guard(cx, Self::on_delete))
            .on_action(guard(cx, Self::on_delete_word_back))
            .on_action(guard(cx, Self::on_delete_word_forward))
            .on_action(guard(cx, Self::on_delete_to_line_start))
            .on_action(guard(cx, Self::on_enter))
            .on_action(guard(cx, Self::on_soft_break))
            .on_action(guard(cx, Self::on_toggle_todo))
            .on_action(guard(cx, Self::on_tab))
            .on_action(guard(cx, Self::on_shift_tab))
            .on_action(guard(cx, Self::on_escape))
            .on_action(guard(cx, Self::on_select_all))
            .on_action(guard(cx, Self::on_copy))
            .on_action(guard(cx, Self::on_copy_markdown))
            .on_action(guard(cx, Self::on_space_cjk))
            .on_action(guard(cx, |e, _: &k::FormatJson, w, cx| e.format_json(JsonFormat::Pretty, w, cx)))
            .on_action(guard(cx, |e, _: &k::CompactJson, w, cx| e.format_json(JsonFormat::Compact, w, cx)))
            .on_action(guard(cx, Self::on_cut))
            .on_action(guard(cx, Self::on_paste))
            .on_action(guard(cx, Self::on_paste_plain))
            .on_action(guard(cx, Self::on_undo))
            .on_action(guard(cx, Self::on_redo))
            .on_action(guard(cx, Self::on_save))
            .on_action(guard(cx, Self::on_bold))
            .on_action(guard(cx, Self::on_add_comment))
            .on_action(guard(cx, Self::on_italic))
            .on_action(guard(cx, Self::on_underline))
            .on_action(guard(cx, Self::on_strike))
            .on_action(guard(cx, Self::on_inline_code))
            .on_action(guard(cx, Self::on_link))
            .on_action(guard(cx, Self::on_annotate))
            .on_action(guard(cx, Self::on_copy_format))
            .on_action(guard(cx, Self::on_paste_format))
            .on_action(guard(cx, Self::on_select_next_occurrence))
            .on_action(guard(cx, Self::on_ai_rewrite))
            .on_action(guard(cx, Self::on_apply_last_color))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset1, w, cx| e.preset_key(0, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset2, w, cx| e.preset_key(1, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset3, w, cx| e.preset_key(2, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset4, w, cx| e.preset_key(3, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset5, w, cx| e.preset_key(4, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset6, w, cx| e.preset_key(5, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset7, w, cx| e.preset_key(6, w, cx)))
            .on_action(guard(cx, |e, _: &k::ApplyColorPreset8, w, cx| e.preset_key(7, w, cx)))
            .on_action(guard(cx, Self::on_insert_reminder))
            .on_action(guard(cx, Self::on_turn_text))
            .on_action(guard(cx, Self::on_turn_h1))
            .on_action(guard(cx, Self::on_turn_h2))
            .on_action(guard(cx, Self::on_turn_h3))
            .on_action(guard(cx, Self::on_turn_h4))
            .on_action(guard(cx, Self::on_turn_h5))
            .on_action(guard(cx, Self::on_turn_h6))
            .on_action(guard(cx, Self::on_turn_h7))
            .on_action(guard(cx, Self::on_turn_h8))
            .on_action(guard(cx, Self::on_turn_h9))
            .on_action(guard(cx, Self::on_turn_ordered))
            .on_action(guard(cx, Self::on_turn_bullet))
            .on_action(guard(cx, Self::on_turn_todo))
            .on_action(guard(cx, Self::on_turn_code))
            .on_action(guard(cx, Self::on_turn_quote))
            .on_action(guard(cx, Self::on_insert_divider))
            .on_action(guard(cx, Self::on_insert_table))
            .on_action(guard(cx, Self::on_align_left))
            .on_action(guard(cx, Self::on_align_center))
            .on_action(guard(cx, Self::on_align_right))
            .on_action(guard(cx, Self::on_align_justify))
            .on_action(guard(cx, Self::on_move_block_up))
            .on_action(guard(cx, Self::on_move_block_down))
    }

    fn pos_at(&self, p: Point<Pixels>) -> Option<(Pos, bool)> {
        let atomic = {
            let bb = self.block_bounds.borrow();
            bb.iter()
                .filter(|(_, b)| b.contains(&p))
                .find_map(|(&id, _)| {
                    let b = self.core.block(id)?;
                    (!b.kind.has_text() && !b.kind.is_container() && !matches!(b.kind, BlockKind::Table(_))).then_some(id)
                })
        };
        if let Some(id) = atomic {
            return Some((Pos::new(id, 0), false));
        }
        let pinned = self.tables.stuck.borrow().iter().find(|(_, b)| b.contains(&p)).map(|(t, _)| *t);
        let ids: Vec<BlockId> = match pinned.and_then(|t| self.core.table(t)) {
            Some(t) => super::table::first_row_text(t),
            None => self.cache.borrow().keys().copied().filter(|&id| id == TITLE || self.core.text_of(id).is_some()).collect(),
        };
        let clips: HashMap<BlockId, Bounds<Pixels>> = self
            .code_hscroll
            .borrow()
            .iter()
            .filter_map(|(&id, (scroll, _))| {
                if !matches!(self.core.kind_of(id), Some(BlockKind::Code { wrap: false, .. })) {
                    return None;
                }
                let b = scroll.bounds();
                (b.size.width > px(0.)).then_some((id, b))
            })
            .collect();
        let (mut pos, mut at_row_end) = hit_test_clipped(&self.cache, p, &ids, &clips)?;
        if let Some((table, _, _)) = self.core.cell_of(pos.block)
            && let Some((r, c)) = self.slot_at(table, if pinned == Some(table) {
                self.tables.geo.borrow().get(&(table, false, 0)).map(|b| point(p.x, b.center().y)).unwrap_or(p)
            } else { p }, false)
            && let Some(t) = self.core.table(table)
        {
            let (r, c) = t.origin(if pinned == Some(table) { 0 } else { r }, c);
            let mut cell_ids = Vec::new();
            fn collect_cell_text(blocks: &[Block], out: &mut Vec<BlockId>) {
                let mut hide_below: Option<u8> = None;
                for b in blocks {
                    if let Some(level) = hide_below {
                        match b.kind {
                            BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                            _ => continue,
                        }
                    }
                    if b.kind.has_text() {
                        out.push(b.id);
                        if let BlockKind::Heading { level, .. } = b.kind && b.folded {
                            hide_below = Some(level);
                        }
                        if !b.folded && !b.children.is_empty() {
                            collect_cell_text(&b.children, out);
                        }
                    } else if b.kind.is_container() && !b.children.is_empty() {
                        collect_cell_text(&b.children, out);
                    }
                }
            }
            if let Some(cell) = t.rows.get(r).and_then(|row| row.get(c)) {
                collect_cell_text(&cell.blocks, &mut cell_ids);
            }
            if let Some((cell_pos, cell_row_end)) = hit_test(&self.cache, p, &cell_ids) {
                let cache = self.cache.borrow();
                let last = cell_ids.iter().rev().find(|id| cache.contains_key(id)).copied();
                (pos, at_row_end) = if let Some(id) = last
                    && cache.get(&id).is_some_and(|l| p.y > l.bounds.bottom())
                {
                    (Pos::new(id, self.core.len_of(id)), false)
                } else {
                    (cell_pos, cell_row_end)
                };
            }
        }
        if matches!(self.core.kind_of(pos.block), Some(BlockKind::Code { wrap: false, .. }))
            && let Some((scroll, _)) = self.code_hscroll.borrow().get(&pos.block)
        {
            let b = scroll.bounds();
            if b.size.width > px(0.) {
                let clamped_x = clamp_code_viewport_x(p.x, b);
                if clamped_x != p.x
                    && let Some(l) = self.cache.borrow().get(&pos.block)
                {
                    let (offset, row_end) = l.caret_for(point(clamped_x, p.y));
                    (pos, at_row_end) = (Pos::new(pos.block, offset), row_end);
                }
            }
        }
        Some((Pos::new(pos.block, pos.offset.min(self.core.len_of(pos.block))), at_row_end))
    }

    pub fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.cm.text_sel = None;
        self.hide_peek(cx);
        self.reminder_blur(window, cx);
        self.menu = None;
        self.slash = None;
        if self.ai_rewrite.read(cx).is_open() {
            self.ai_rewrite.update(cx, |p, cx| p.close(cx));
        }
        self.col_sel_drag = None;
        self.toolbar_hidden = false;
        self.finish_marked();
        self.tables.danger = false;
        self.hide_link_card(cx);
        self.link_ui.target = None;
        self.link_ui.click = None;
        self.btn_press_reset();
        self.gap_press = None;
        self.marquee = None;
        self.tw_centred = false;
        if self.format_painter.is_none() && !ev.modifiers.shift && self.button_press(ev.position) {
            window.prevent_default();
            return cx.notify();
        }
        if self.format_painter.is_none() && ev.click_count == 1 && !ev.modifiers.shift && self.gap_at(ev.position).is_some() {
            self.gap_press = Some(ev.position);
            self.core.clear_block_sel();
            return cx.notify();
        }
        let Some((pos, at_row_end)) = self.pos_at(ev.position) else { return };
        if self.format_painter.is_none()
            && ev.click_count == 1
            && !ev.modifiers.shift
            && let Some(s) = self.cell_edge_at(pos.block, ev.position)
        {
            self.core.clear_extra_cursors();
            self.core.select_cells(s);
            self.goal_x = None;
            self.dragging = false;
            self.restart_blink(window, cx);
            return cx.notify();
        }
        if ev.click_count == 1
            && ev.modifiers.alt
            && !self.read_only
            && self.format_painter.is_none()
            && (!self.vim_enabled() || self.vim.mode == fdl_core::editor::vim::VimMode::Insert)
        {
            self.core.clear_block_sel();
            self.goal_x = None;
            if ev.modifiers.shift {
                self.set_caret(pos, false);
                self.col_sel_drag = Some(ColumnDrag { anchor_pos: pos, anchor_x: ev.position.x, anchor_y: ev.position.y });
                self.dragging = true;
                self.toolbar_hidden = true;
            } else {
                self.core.add_cursor(pos);
                self.caret_row_end = at_row_end.then_some((pos.block, pos.offset));
                self.dragging = false;
            }
            self.restart_blink(window, cx);
            return cx.notify();
        }
        let eq = self.cache.borrow().get(&pos.block).and_then(|l| l.equation_at(ev.position));
        if let Some(ix) = eq
            && self.format_painter.is_none()
            && !ev.modifiers.shift
            && !self.read_only
        {
            window.prevent_default();
            return self.open_equation_editor(Pos::new(pos.block, ix), window, cx);
        }
        if self.format_painter.is_none() && ev.click_count == 1 && !ev.modifiers.shift && self.link_under(ev.position).is_some() {
            self.link_press(pos);
        } else if self.format_painter.is_none() && ev.click_count == 1 && !ev.modifiers.shift && let Some((_, tag)) = self.tag_under(ev.position) {
            self.tag_press(tag);
        }
        self.core.clear_block_sel();
        self.goal_x = None;
        let text = self.core.text_of(pos.block).map(|t| t.text.clone()).unwrap_or_default();
        let is_code = matches!(self.core.kind_of(pos.block), Some(BlockKind::Code { .. }));
        if ev.modifiers.shift {
            self.set_caret(pos, true);
            self.cell_drag_to(ev.position, cx);
        } else if let Some(r) = click_selection_range(&text, pos.offset, ev.click_count, is_code) {
            self.set_caret(Pos::new(pos.block, r.start), false);
            self.core.sel.head = Pos::new(pos.block, r.end);
        } else {
            self.set_caret(pos, false);
            self.caret_row_end = at_row_end.then_some((pos.block, pos.offset));
        }
        if self.core.equation_on_leave() { self.changed_preserving_viewport(window, cx); }
        self.dragging = ev.click_count == 1;
        if !self.dragging {
            self.vim_after_pointer();
        }
        if ev.click_count >= 2 && self.format_painter.is_some() {
            self.apply_format_painter(window, cx);
            return;
        }
        if self.dragging && !ev.modifiers.shift && self.beside_column(ev.position) {
            self.marquee = self.top_block_near(ev.position.y).map(|anchor| Marquee { from: ev.position, scroll: self.list.scroll_px_offset_for_scrollbar().y, anchor, on: false, at: ev.position });
        }
        self.restart_blink(window, cx);
        cx.notify();
    }

    pub(super) fn select_code_line(&mut self, block: BlockId, line_idx: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.cm.text_sel = None;
        self.hide_peek(cx);
        self.reminder_blur(window, cx);
        self.menu = None;
        self.slash = None;
        self.col_sel_drag = None;
        self.tables.danger = false;
        self.hide_link_card(cx);
        self.marquee = None;
        self.finish_marked();
        self.core.clear_block_sel();
        self.goal_x = None;
        self.dragging = false;
        let Some(text) = self.core.text_of(block).map(|t| t.text.clone()) else { return };
        let Some(r) = hard_line_range(&text, line_idx) else { return };
        if extend && self.core.sel.anchor.block == block {
            let anchor_line = line_range_at(&text, self.core.sel.anchor.offset);
            if r.start < anchor_line.start {
                self.set_caret(Pos::new(block, anchor_line.end), false);
                self.core.sel.head = Pos::new(block, r.start);
            } else {
                self.set_caret(Pos::new(block, anchor_line.start), false);
                self.core.sel.head = Pos::new(block, r.end);
            }
        } else {
            self.set_caret(Pos::new(block, r.start), false);
            self.core.sel.head = Pos::new(block, r.end);
        }
        if self.core.equation_on_leave() { self.changed_preserving_viewport(window, cx); }
        self.vim_after_pointer();
        self.restart_blink(window, cx);
        cx.notify();
    }

    pub fn on_right_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.menu = None;
        self.spell.menu = None;
        self.slash = None;
        self.finish_marked();
        self.hide_link_card(cx);
        self.cm.ctx_thread = None;
        if self.read_only {
            let Some((pos, _)) = self.pos_at(ev.position) else { return cx.notify() };
            self.cm.ctx_thread = self.comment_at(pos);
            let sel = self.core.selection_holds(pos);
            self.menu = Some(Menu::Ctx { pos: self.rel(ev.position), kind: CtxKind::ReadOnly { sel }, sub: None });
            return cx.notify();
        }
        self.dragging = false;
        self.gap_press = None;
        self.tables.danger = false;
        let Some((pos, at_row_end)) = self.pos_at(ev.position) else { return cx.notify() };
        if let Some((block, row, col)) = self.core.cell_of(pos.block) {
            self.menu = Some(Menu::Ctx { pos: self.rel(ev.position), kind: CtxKind::Cell { block, row, col }, sub: None });
            return cx.notify();
        }
        if pos.block != TITLE && !self.core.block(pos.block).is_some_and(|b| b.kind.has_text()) {
            return self.open_block_menu(pos.block, false, window, cx);
        }
        let in_sel = self.core.selection_holds(pos);
        self.cm.ctx_thread = self.comment_at(pos);
        if !in_sel && self.spell_right_click(pos, self.rel(ev.position), window, cx) { return }
        if !in_sel {
            self.core.clear_block_sel();
            self.set_caret(pos, false);
            self.caret_row_end = at_row_end.then_some((pos.block, pos.offset));
            self.restart_blink(window, cx);
        }
        let kind = if in_sel { CtxKind::Selection } else if pos.block == TITLE { CtxKind::Title } else { CtxKind::Caret };
        self.menu = Some(Menu::Ctx { pos: self.rel(ev.position), kind, sub: None });
        cx.notify();
    }

    fn drag_hscroll_target(&self) -> Option<ScrollHandle> {
        if self.marquee.is_some() || self.core.cell_sel.is_some() {
            return None;
        }
        let block = self.core.sel.head.block;
        if !matches!(self.core.kind_of(block), Some(BlockKind::Code { wrap: false, .. })) {
            return None;
        }
        let scroll = self.code_hscroll.borrow().get(&block)?.0.clone();
        let b = scroll.bounds();
        (b.size.width > px(0.) && scroll.max_offset().x > px(0.)).then_some(scroll)
    }

    fn drag_autoscroll_needed(&self, p: Point<Pixels>) -> bool {
        let v = self.list.viewport_bounds();
        if p.y < v.top() + px(20.) || p.y > v.bottom() - px(20.) {
            return true;
        }
        if let Some(scroll) = self.drag_hscroll_target() {
            let b = scroll.bounds();
            let (active, _) = code_hscroll_drag_step(
                f32::from(p.x),
                f32::from(b.left()),
                f32::from(b.right()),
                f32::from(scroll.offset().x),
                f32::from(scroll.max_offset().x),
                0.,
            );
            return active;
        }
        false
    }

    pub fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_at = Some(p);
        if let Some(cd) = self.col_sel_drag {
            self.column_drag_to(cd, p, cx);
            return;
        }
        if self.marquee.is_some() {
            return self.marquee_to(p, cx);
        }
        if self.cell_drag_to(p, cx) {
            return;
        }
        let mut notify = false;
        if let Some((pos, at_row_end)) = self.pos_at(p)
            && pos != self.core.sel.head
        {
            self.core.sel.head = pos;
            self.caret_row_end = at_row_end.then_some((pos.block, pos.offset));
            notify = true;
        }
        if notify || self.drag_autoscroll_needed(p) {
            cx.notify();
        }
    }

    fn beside_column(&self, p: Point<Pixels>) -> bool {
        let bb = self.block_bounds.borrow();
        let (l, r) = self.core.doc.blocks.iter().filter_map(|b| bb.get(&b.id)).fold((f32::MAX, f32::MIN), |(l, r), b| (l.min(f32::from(b.left())), r.max(f32::from(b.right()))));
        l <= r && self.list.viewport_bounds().contains(&p) && (f32::from(p.x) < l - 4. || f32::from(p.x) > r + 4.)
    }

    fn top_block_near(&self, y: Pixels) -> Option<BlockId> {
        let bb = self.block_bounds.borrow();
        let y = f32::from(y);
        self.core.doc.blocks.iter().filter_map(|b| bb.get(&b.id).map(|r| (b.id, r))).min_by(|(_, a), (_, b)| {
            let d = |r: &Bounds<Pixels>| (f32::from(r.top()) - y).max(y - f32::from(r.bottom())).max(0.);
            d(a).total_cmp(&d(b))
        }).map(|(id, _)| id)
    }

    fn marquee_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(m) = &mut self.marquee else { return };
        m.at = p;
        if !m.on {
            let d = p - m.from;
            if f32::from(d.x).hypot(f32::from(d.y)) <= 4. { return }
            m.on = true;
            self.link_ui.click = None;
            self.toolbar_hidden = true;
        }
        let anchor = m.anchor;
        if let Some(head) = self.top_block_near(p.y) { self.core.select_blocks(anchor, head); }
        cx.notify();
    }

    pub(super) fn marquee_box(&self) -> Option<Bounds<Pixels>> {
        let m = self.marquee.filter(|m| m.on)?;
        let from = point(m.from.x, m.from.y + self.list.scroll_px_offset_for_scrollbar().y - m.scroll);
        Some(clamp_marquee_box(from, m.at, self.list.viewport_bounds()))
    }

    pub(super) fn text_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.drag_at.filter(|_| self.dragging) else { return };
        let active = window.is_window_active();
        if *self.drag_active.get_or_insert(active) && !active {
            self.drag_scrolled = None;
            self.drag_hscroll_pending = false;
            return;
        }
        let v = self.list.viewport_bounds();
        let vdir = if at.y < v.top() + px(20.) { -1. } else if at.y > v.bottom() - px(20.) { 1. } else { 0. };
        let h_target = self.drag_hscroll_target();
        let h_pending = std::mem::take(&mut self.drag_hscroll_pending);
        let h_in_zone = h_target.as_ref().is_some_and(|scroll| {
            let b = scroll.bounds();
            code_hscroll_drag_step(
                f32::from(at.x),
                f32::from(b.left()),
                f32::from(b.right()),
                f32::from(scroll.offset().x),
                f32::from(scroll.max_offset().x),
                0.,
            )
            .0
        });
        if vdir != 0. || h_in_zone || h_pending {
            self.drag_to(at, cx);
        }
        if vdir == 0. && !h_in_zone {
            self.drag_scrolled = None;
            return;
        }
        let now = web_time::Instant::now();
        let dt = self.drag_scrolled.map_or(0., |t| (now - t).as_secs_f32().min(0.05));
        self.drag_scrolled = Some(now);
        if vdir != 0. {
            self.list.scroll_by(px(vdir * 600. * dt));
        }
        if let Some(scroll) = h_target
            && h_in_zone
        {
            let b = scroll.bounds();
            let off = scroll.offset();
            let max = scroll.max_offset().x;
            let (keep, next_x) = code_hscroll_drag_step(
                f32::from(at.x),
                f32::from(b.left()),
                f32::from(b.right()),
                f32::from(off.x),
                f32::from(max),
                dt,
            );
            if keep && (next_x - f32::from(off.x)).abs() > 0.01 {
                scroll.set_offset(point(px(next_x), off.y));
                self.drag_hscroll_pending = true;
            }
        }
        window.request_animation_frame();
    }

    fn column_drag_to(&mut self, cd: ColumnDrag, p: Point<Pixels>, cx: &mut Context<Self>) {
        let lo_y = cd.anchor_y.min(p.y);
        let hi_y = cd.anchor_y.max(p.y);
        let anchor_cell = self.core.cell_of(cd.anchor_pos.block);
        let us = self.core.units();
        let mut sels: Vec<Selection> = Vec::new();
        {
            let cache = self.cache.borrow();
            for u in &us {
                if !u.text {
                    continue;
                }
                if let Some((tid, _, col)) = anchor_cell
                    && self.core.cell_of(u.id).is_none_or(|(t, _, c)| t != tid || c != col)
                {
                    continue;
                }
                let Some(l) = cache.get(&u.id) else { continue };
                let len = self.core.len_of(u.id);
                for (ri, r) in l.rows.iter().enumerate() {
                    let top = l.bounds.top() + r.y;
                    let bot = top + r.h;
                    if bot >= lo_y && top <= hi_y {
                        let a = l.index_in_row(ri, cd.anchor_x).min(len);
                        let b = l.index_in_row(ri, p.x).min(len);
                        sels.push(Selection { anchor: Pos::new(u.id, a), head: Pos::new(u.id, b) });
                    }
                }
            }
        }
        if sels.is_empty() {
            if let Some((head, _)) = self.pos_at(p) {
                let lo = cd.anchor_pos.offset.min(head.offset);
                let hi = cd.anchor_pos.offset.max(head.offset);
                self.core.set_column_selection(cd.anchor_pos.block, head.block, lo..hi);
            }
        } else if p.y < cd.anchor_y {
            let primary = sels.remove(0);
            self.core.set_multi_selections(primary, sels);
        } else {
            let primary = sels.pop().unwrap();
            self.core.set_multi_selections(primary, sels);
        }
        cx.notify();
    }

    pub fn end_drag(&mut self, p: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            let clicked_link = self.link_ui.click.is_some();
            if let Some(p) = p {
                self.drag_to(p, cx);
                self.link_release(cx);
            }
            let was_marquee = self.marquee.as_ref().is_some_and(|m| m.on);
            self.link_ui.click = None;
            self.dragging = false;
            self.col_sel_drag = None;
            self.marquee = None;
            self.drag_at = None;
            self.drag_scrolled = None;
            self.drag_hscroll_pending = false;
            self.drag_active = None;
            if was_marquee && self.core.in_block_mode() {
                self.toolbar_hidden = false;
            }
            self.vim_after_pointer();
            if p.is_some() && !clicked_link && self.format_painter.is_some() {
                self.apply_format_painter(window, cx);
                return;
            }
            if p.is_some()
                && !clicked_link
                && !self.read_only
                && self.core.sel.is_collapsed()
                && self.menu.is_none()
                && self.slash.is_none()
                && !self.core.in_block_mode()
                && let Some((range, _)) = self.core.annotation_span_at(self.core.sel.head)
            {
                self.menu = Some(Menu::MarkBar { block: self.core.sel.head.block, range });
            }
            cx.notify();
        }
    }

    pub fn on_hover_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.resizing_image() {
            return match ev.pressed_button {
                Some(MouseButton::Left) => self.resize_to(ev.position.x, cx),
                _ => self.end_resize(cx),
            };
        }
        if self.crop_dragging() {
            return match ev.pressed_button {
                Some(MouseButton::Left) => self.crop_drag_to(ev.position, ev.modifiers.shift, cx),
                _ => self.end_crop_drag(cx),
            };
        }
        if self.block_drag.is_some() {
            return self.block_drag_move(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx);
        }
        if self.tables.drag.is_some() {
            return self.table_drag_move(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx);
        }
        if self.col_drag.is_some() {
            match ev.pressed_button {
                Some(MouseButton::Left) => self.col_drag_to(ev.position.x, cx),
                _ => self.end_col_drag(window, cx),
            }
            return;
        }
        if self.embeds.height_drag.is_some() {
            match ev.pressed_button {
                Some(MouseButton::Left) => self.embed_height_drag_to(f32::from(ev.position.y), cx),
                _ => self.end_embed_height_drag(window, cx),
            }
            return;
        }
        if self.dragging {
            match ev.pressed_button {
                Some(MouseButton::Left) => self.drag_to(ev.position, cx),
                _ => self.end_drag(None, window, cx),
            }
        }
        let p = ev.position;
        if self.typing && self.hover_target(p) != self.hover {
            self.typing = false;
            cx.notify();
        }
        if matches!(self.menu, Some(Menu::CalloutColor { .. })) {
            return;
        }
        if ev.pressed_button.is_none() { self.comment_peek_hover(Some(p), cx) }
        if self.read_only {
            return;
        }
        if ev.pressed_button.is_none() {
            self.image_hover(p, cx);
            self.link_hover(Some(p), cx);
            self.button_hover(Some(p), cx);
        }
        if ev.pressed_button.is_some() || matches!(self.menu, Some(Menu::Block { .. }) | Some(Menu::Add { .. })) {
            return;
        }
        if super::catalogue::outline_contains_pointer(self.cat_rect.get(), p)
            || self.cat_pin_rect.get().is_some_and(|r| r.dilate(px(2.)).contains(&p))
        {
            if self.hover.take().is_some() { cx.notify(); }
            return;
        }
        let best = self.hover_target(p);
        if best.is_some() && best != self.hover {
            self.hover = best;
            cx.notify();
        } else if best.is_none() {
            self.hover_left(p, cx);
        }
    }

    pub(super) fn hover_left(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(id) = self.hover else { return };
        if super::catalogue::outline_contains_pointer(self.cat_rect.get(), p)
            || self.cat_pin_rect.get().is_some_and(|r| r.dilate(px(2.)).contains(&p))
        {
            self.hover = None;
            cx.notify();
            return;
        }
        if self.dragging || self.block_drag.is_some() || matches!(self.menu, Some(Menu::Block { .. }) | Some(Menu::Add { .. })) {
            return;
        }
        let near = self.block_bounds.borrow().get(&id).is_some_and(|b| {
            Bounds::from_corners(point(b.left() - px(62.), b.top() - px(12.)), point(b.right(), b.bottom() + px(12.))).contains(&p)
        }) || self.handle_rect(id, self.is_empty_line(id)).is_some_and(|r| r.dilate(px(4.)).contains(&p));
        if !near {
            self.hover = None;
            cx.notify();
        }
    }

    pub(super) fn hover_target(&self, p: Point<Pixels>) -> Option<BlockId> {
        let bb = self.block_bounds.borrow();
        let mut best: Option<(f32, BlockId)> = None;
        for id in &self.handle_targets {
            let Some(b) = bb.get(id) else { continue };
            let ext = Bounds::from_corners(point(b.left() - px(62.), b.top()), b.bottom_right());
            if ext.contains(&p) && !(self.narrow_handle(*id) && p.x < b.left() + px(self.handle_dx(*id, false) - 2.)) {
                let area = f32::from(b.size.width) * f32::from(b.size.height);
                if best.is_none_or(|(a, _)| area < a) {
                    best = Some((area, *id));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    pub fn on_click_below(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.read_only {
            return;
        }
        self.menu = None;
        self.slash = None;
        self.core.clear_block_sel();
        let id = self.core.trailing_line();
        self.set_caret(Pos::new(id, 0), false);
        cx.stop_propagation();
        self.changed(window, cx);
    }

    pub fn open_block_menu(&mut self, block: BlockId, add: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.slash = None;
        if add {
            self.core.clear_block_sel();
            self.core.set_single_sel(Selection::caret(Pos::new(block, 0)));
            self.menu = Some(Menu::Add { block, selected: usize::MAX });
            self.size_pick = (0, 0);
            self.slash_scroll.set_offset(Point::default());
        } else {
            self.core.menu_targets(block);
            self.toolbar_hidden = true;
            self.menu = Some(Menu::Block { block, sub: None });
        }
        cx.notify();
    }

    pub fn block_menu_action(&mut self, block: BlockId, act: BlockAct, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(act, BlockAct::HeaderRow | BlockAct::HeaderCol | BlockAct::LineNumbers) {
            self.menu = None;
        }
        match act {
            BlockAct::Cut => {
                self.core.menu_targets(block);
                self.copy_selection(cx);
                self.core.delete_selected_blocks();
            }
            BlockAct::Copy => {
                self.core.menu_targets(block);
                self.copy_selection(cx);
            }
            BlockAct::Delete => {
                self.core.menu_targets(block);
                self.core.delete_selected_blocks();
            }
            BlockAct::LineNumbers => {
                self.core.checkpoint(core::EditKind::Other);
                if let Some(BlockKind::Code { lines, .. }) = self.core.block_mut(block).map(|b| &mut b.kind) { *lines = !*lines; }
                return self.changed_preserving_viewport(window, cx);
            }
            BlockAct::Json(f) => {
                self.core.block_sel = None;
                self.core.set_single_sel(Selection::caret(Pos::new(block, 0)));
                return self.format_json(f, window, cx);
            }
            BlockAct::Comment => {
                self.core.menu_targets(block);
                return self.start_comment(window, cx);
            }
            BlockAct::Indent => {
                self.core.menu_targets(block);
                self.core.indent();
            }
            BlockAct::Outdent => {
                self.core.menu_targets(block);
                self.core.outdent();
            }
            BlockAct::Align(a) => {
                let ids = self.core.menu_targets(block);
                if a != Align::Justify || ids.iter().all(|&id| self.justify_allowed(id)) {
                    self.core.set_align(&ids, a);
                }
            }
            BlockAct::Turn(kind) => {
                let kind = match kind {
                    BlockKind::Code { .. } => BlockKind::new_code(None),
                    BlockKind::Callout { .. } => self.new_callout_kind(),
                    k => k,
                };
                let children: Option<Vec<BlockId>> = self
                    .core
                    .block(block)
                    .filter(|b| matches!(b.kind, BlockKind::Callout { .. }))
                    .map(|b| b.children.iter().map(|c| c.id).collect());
                self.explicit_code_lang.remove(&block);
                match children {
                    Some(ids) if matches!(kind, BlockKind::Callout { .. }) => {
                        for id in &ids { self.explicit_code_lang.remove(id); }
                        self.core.unwrap_container(&ids);
                    }
                    Some(ids) => {
                        for id in &ids { self.explicit_code_lang.remove(id); }
                        self.core.turn_into(&ids, kind);
                    }
                    None => {
                        let ids = self.core.menu_targets(block);
                        for id in &ids { self.explicit_code_lang.remove(id); }
                        self.core.turn_into(&ids, kind);
                    }
                }
                self.core.clear_block_sel();
                let sel = self.core.sel;
                if sel.anchor.block != block || sel.head.block != block {
                    let end = self.core.text_of(block).map_or(0, |t| t.len());
                    self.core.set_single_sel(Selection::caret(Pos::new(block, end)));
                }
            }
            BlockAct::HeaderRow => self.core.table_toggle_header_row(block),
            BlockAct::HeaderCol => self.core.table_toggle_header_col(block),
            BlockAct::DistributeCols => self.core.table_distribute(block),
            BlockAct::Caption => {
                self.core.clear_block_sel();
                self.core.cell_sel = None;
                self.tables.caption_open = Some((block, false));
                self.focus_caption(block, super::caption::CaptionKind::Table, window, cx);
                return;
            }
        }
        window.focus(&self.focus, cx);
        self.changed(window, cx);
    }

    pub fn scroll_to_block(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.restore_top = None;
        self.reveal = Some((super::render::Reveal::Block(id), 0));
        if let Some(u) = self.core.units().iter().find(|u| u.id == id) {
            self.core.set_single_sel(Selection::caret(Pos::new(u.id, 0)));
        }
        cx.notify();
    }

    fn type_text(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_mark_bar();
        self.core.cell_sel = None;
        if s.is_empty() {
            self.core.delete_selection();
            return self.changed(window, cx);
        }
        let s: std::borrow::Cow<'_, str> = if s.contains('\r') {
            std::borrow::Cow::Owned(s.replace('\r', "\n"))
        } else {
            std::borrow::Cow::Borrowed(s)
        };
        let s: &str = s.as_ref();
        if s == "\n" {
            return;
        }
        if self.core.has_extra_cursors() {
            self.core.insert_text(s);
            self.toolbar_hidden = true;
            self.goal_x = None;
            return self.changed(window, cx);
        }
        if let Some(first) = s.chars().next().filter(|c| matches!(c, '`' | '~')) && s.len() > first.len_utf8() && !s.contains('\n') {
            let (mark, rest) = s.split_at(first.len_utf8());
            self.type_text(mark, window, cx);
            return self.type_text(rest, window, cx);
        }
        self.sync_typing();
        if self.core.pair_before(s) {
            self.vim.note_inserted_text(s);
            self.core.markdown_inline_shortcut();
            self.toolbar_hidden = true;
            self.goal_x = None;
            return self.changed(window, cx);
        }
        self.core.insert_text(s);
        self.vim.note_inserted_text(s);
        if crate::settings::prefs().cjk_spacing { self.core.space_typed(s.len()); }
        self.core.smart_typed(s);
        self.core.calc_typed(s);
        self.core.pair_typed(s);
        if s == " " {
            let _ = self.core.markdown_block_shortcut() || self.core.markdown_divider() || self.core.autolink();
        } else if s == "-" {
            self.core.markdown_divider();
        }
        self.core.markdown_inline_shortcut();
        if s == "/" || s == "、" || s == " /" {
            self.maybe_open_slash(s.trim_start().len());
        } else if let Some(c) = s.chars().last().filter(|c| matches!(c, '@' | '＠')) {
            self.maybe_open_mention(c.len_utf8());
        }
        self.toolbar_hidden = true;
        self.goal_x = None;
        self.changed(window, cx);
    }

    pub(super) fn sync_typing(&mut self) {
        let p = crate::settings::prefs();
        self.core.backspace_to_title = p.backspace_to_title;
        self.core.typing = fdl_core::editor::core::Typing {
            md_shortcuts: p.md_shortcuts,
            auto_pair: p.auto_pair,
            smart_punct: p.smart_punct,
            calc: p.calc,
            code_indent: match p.code_indent.as_str() { "2" => 2, "tab" => 0, _ => 4 },
        };
    }

    fn head_text(&self) -> Option<&str> {
        if self.core.in_block_mode() {
            return None;
        }
        self.core.text_of(self.core.sel.head.block).map(|t| t.text.as_str())
    }

    fn reported_range(&self, text: &str) -> (Range<usize>, bool) {
        let s = self.core.sel;
        let h = s.head.offset.min(text.len());
        if s.anchor.block == s.head.block {
            let a = s.anchor.offset.min(text.len());
            (a.min(h)..a.max(h), h < a)
        } else {
            (h..h, false)
        }
    }
}

#[derive(Clone, Copy)]
enum ListKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Close,
    CloseAndPass,
}

#[derive(Clone, Copy)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
}

#[derive(Clone)]
pub enum BlockAct {
    Cut,
    Copy,
    Delete,
    Comment,
    Indent,
    Outdent,
    Align(Align),
    Turn(BlockKind),
    Json(JsonFormat),
    LineNumbers,
    HeaderRow,
    HeaderCol,
    DistributeCols,
    Caption,
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let t = self.head_text()?;
        let r = clamp_range(t, from16(t, range.start)..from16(t, range.end));
        actual.replace(to16(t, r.start)..to16(t, r.end));
        Some(t[r].to_string())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.head_text()?.encode_utf16().count())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let t = self.head_text()?;
        let (r, reversed) = self.reported_range(t);
        Some(UTF16Selection { range: to16(t, r.start)..to16(t, r.end), reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (b, r) = self.marked_range()?;
        if b != self.core.sel.head.block {
            return None;
        }
        let t = self.core.text_of(b)?;
        let r = live_marked(&t.text, Some(r))?;
        Some(to16(&t.text, r.start)..to16(&t.text, r.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.marked_range();
        let finished = self.core.finish_composition();
        self.sync_marked();
        let Some((b, r)) = prev else {
            if finished { self.changed(window, cx); }
            return;
        };
        let s = self.core.sel;
        let shortcut = s.is_collapsed() && s.head == Pos::new(b, r.end)
            && self.core.text_of(b).and_then(|t| t.text.get(r.clone())).is_some_and(|m| m == "`" || m == "~")
            && self.core.markdown_inline_shortcut();
        if finished || shortcut {
            self.changed(window, cx);
        }
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        if self.read_only || self.core.in_block_mode() || self.menu_holds_keys() || self.md_preview_held() {
            return;
        }
        let head = self.core.sel.head.block;
        if self.core.is_composing() {
            let orig = self.core.composition_orig();
            self.cancel_marked();
            if let Some((b, r)) = orig {
                self.core.sel = Selection { anchor: Pos::new(b, r.start), head: Pos::new(b, r.end) };
            }
        } else if let Some(r16) = range
            && let Some(r) = self.head_text().and_then(|t| {
                let (rep, _) = self.reported_range(t);
                let r = from16(t, r16.start)..from16(t, r16.end);
                (r != rep).then_some(r)
            })
        {
            self.core.set_single_sel(Selection { anchor: Pos::new(head, r.start), head: Pos::new(head, r.end) });
        }
        self.type_text(text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        new_sel: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_hidden = true;
        if self.read_only || self.core.in_block_mode() || self.menu_holds_keys() || self.md_preview_held() {
            return;
        }
        self.dismiss_mark_bar();
        if self.core.text_of(self.core.sel.head.block).is_none() || self.core.sel.head.block != self.core.sel.anchor.block {
            if !self.core.sel.is_collapsed() {
                self.core.delete_selection();
            }
            if self.core.text_of(self.core.sel.head.block).is_none() {
                self.core.insert_text("");
            }
        }
        let head = self.core.sel.head.block;
        let r = {
            let t = self.core.text_of(head).map(|t| t.text.as_str()).unwrap_or("");
            let marked = self.marked_range().filter(|(b, _)| *b == head).and_then(|(_, r)| live_marked(t, Some(r)));
            clamp_range(t, match (marked, range) {
                (Some(r), _) => r,
                (_, Some(r16)) => from16(t, r16.start)..from16(t, r16.end),
                _ => self.reported_range(t).0,
            })
        };
        let ns_bytes = new_sel.map(|ns| from16(text, ns.start)..from16(text, ns.end));
        self.core.preview_composition(head, r, text, ns_bytes);
        self.sync_marked();
        self.sync_slash();
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let head = self.core.sel.head.block;
        let t = self.core.text_of(head)?.text.as_str();
        let cache = self.cache.borrow();
        let l = cache.get(&head)?;
        let at = |ix: usize| {
            if self.caret_row_end == Some((head, ix)) { l.position_at_row_end(ix) } else { l.position_for(ix) }
        };
        let a = at(from16(t, range.start));
        let b = at(from16(t, range.end));
        let r = Bounds::from_corners(a, point(b.x.max(a.x), b.y + l.line_height));
        Some(r)
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let head = self.core.sel.head.block;
        let t = self.core.text_of(head)?.text.as_str();
        let cache = self.cache.borrow();
        let l = cache.get(&head)?;
        Some(to16(t, l.index_for(p).min(t.len())))
    }
}

fn guard<A: Action, F: Fn(&mut Editor, &A, &mut Window, &mut Context<Editor>) + 'static>(
    cx: &mut Context<Editor>,
    f: F,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |e, a: &A, w, cx| {
        if e.cd.dialog.is_none() && !e.tables_focused(w, cx) {
            f(e, a, w, cx)
        } else {
            cx.propagate()
        }
    })
}

impl Editor {
    pub(crate) fn refresh_theme(&mut self) {
        super::text::sync_emoji_style();
        let on_demand = super::comments::on_demand();
        if on_demand != self.last_comment_on_demand {
            self.last_comment_on_demand = on_demand;
            self.cm.hidden = on_demand;
        }
        let remote = crate::settings::prefs().remote_images;
        if remote && !self.last_remote_images {
            self.img.generation = self.img.generation.wrapping_add(1);
        }
        self.last_remote_images = remote;
        self.board_theme_dirty = true;
        self.items_key = None;
        self.items_synced = None;
        self.item_base_keys.clear();
        self.item_tops.clear();
        self.cat_generation = None;
        self.cat_doc_gen = None;
        self.cat_width.0 = None;
        self.menu = None;
    }
}

fn new_table_file() -> Option<String> {
    if !crate::table::sqlite::available() { return None }
    let name = format!("{}.sqlite", uuid::Uuid::new_v4());
    let path = crate::store::Store::assets_dir().join(&name);
    crate::table::sqlite::create(&path, &crate::table::blank_base()).ok()?;
    fdl_core::paths::portable_in(&path, &crate::store::Store::active_dir())
}

fn clamp_title_selection(sel: Selection, title: &str) -> Selection {
    let clamp = |mut p: Pos| {
        if p.block == TITLE {
            p.offset = title.floor_char_boundary(p.offset.min(title.len()));
        }
        p
    };
    Selection { anchor: clamp(sel.anchor), head: clamp(sel.head) }
}

fn clamp_marquee_box(from: Point<Pixels>, at: Point<Pixels>, view: Bounds<Pixels>) -> Bounds<Pixels> {
    let clamp = |p: Point<Pixels>| point(p.x.clamp(view.left(), view.right()), p.y.clamp(view.top(), view.bottom()));
    let (a, b) = (clamp(from), clamp(at));
    Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
}

pub(crate) fn last_color() -> (Option<ColorName>, Option<ColorName>) {
    let (t, b) = crate::settings::last_colors();
    (t.map(ColorName), b.map(ColorName))
}

static LAST_ANNOTATION: std::sync::LazyLock<std::sync::RwLock<Annotation>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(Annotation::new(AnnotationKind::Circle, None)));

pub(crate) fn last_annotation() -> Annotation {
    LAST_ANNOTATION.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn remember_last_annotation(ann: Annotation) {
    *LAST_ANNOTATION.write().unwrap_or_else(|e| e.into_inner()) = ann;
}

fn apply_scroll_intent(intent: ScrollIntent, autoscroll: &mut bool, reveal: &mut Option<(super::render::Reveal, u8)>) {
    let reveal_caret = intent == ScrollIntent::RevealCaret;
    *autoscroll = reveal_caret;
    if !reveal_caret && matches!(reveal, Some((super::render::Reveal::Caret, _))) {
        *reveal = None;
    }
}

fn is_previewable_md_code_in(core: &Core, id: BlockId) -> bool {
    core.block(id).is_some_and(|b| {
        !b.folded
            && matches!(&b.kind, BlockKind::Code { lang, show_code: false, .. } if super::render::is_markdown_lang(lang))
            && super::render::has_markdown_preview(&b.text.text)
    })
}

pub(crate) fn md_preview_escape_target_in(core: &Core, read_only: bool, md_preview_hold: Option<BlockId>) -> Option<BlockId> {
    if read_only || core.in_block_mode() || core.cell_sel.is_some() {
        return None;
    }
    let id = core.sel.head.block;
    if md_preview_hold == Some(id) {
        return None;
    }
    is_previewable_md_code_in(core, id).then_some(id)
}

fn escape_scroll_intent(action: EditorEscapeAction, keep_md_preview: bool, still_held: bool) -> ScrollIntent {
    if (keep_md_preview || action == EditorEscapeAction::HoldMarkdownPreview) && still_held {
        ScrollIntent::PreserveViewport
    } else {
        ScrollIntent::RevealCaret
    }
}

pub(crate) fn escape_step_scroll_intent(step: EditorEscapeStep, keep_md_preview: bool, still_held: bool) -> ScrollIntent {
    match step {
        EditorEscapeStep::CloseAiRewrite | EditorEscapeStep::CancelFormatPainter => ScrollIntent::PreserveViewport,
        EditorEscapeStep::ClearExtraCursors => {
            if keep_md_preview && still_held {
                ScrollIntent::PreserveViewport
            } else {
                ScrollIntent::RevealCaret
            }
        }
        EditorEscapeStep::Base(action) => escape_scroll_intent(action, keep_md_preview, still_held),
    }
}

fn apply_set_lang(
    core: &mut Core,
    explicit: &mut rustc_hash::FxHashSet<BlockId>,
    last_lang: &mut String,
    block: BlockId,
    lang: &str,
) -> ScrollIntent {
    core.checkpoint(core::EditKind::Other);
    if let Some(b) = core.block_mut(block)
        && let BlockKind::Code { lang: l, raw, .. } = &mut b.kind
    {
        if l != lang { *raw = false; }
        *l = lang.to_string();
    }
    explicit.insert(block);
    *last_lang = lang.to_string();
    crate::settings::remember_code_lang(lang);
    ScrollIntent::PreserveViewport
}

fn code_paste_detect_target_in(
    core: &Core,
    explicit: &rustc_hash::FxHashSet<BlockId>,
    target: BlockId,
) -> Option<BlockId> {
    if !core.is_code(target) || explicit.contains(&target) {
        return None;
    }
    let text = core.text_of(target).map(|t| t.text.as_str()).unwrap_or("");
    if text.trim().is_empty() {
        return Some(target);
    }
    let (s, e) = core.ordered();
    if s.block == target && e.block == target {
        let before = text.get(..s.offset).unwrap_or("");
        let after = text.get(e.offset..).unwrap_or("");
        if before.trim().is_empty() && after.trim().is_empty() {
            return Some(target);
        }
    }
    None
}

fn autodetect_code_lang_in(core: &mut Core, target: Option<BlockId>, hint: Option<String>) {
    let Some(id) = target else { return };
    let Some(text) = core.text_of(id).map(|t| t.text.clone()) else { return };
    if text.trim().is_empty() {
        return;
    }
    let detected = hint
        .filter(|l| !l.trim().is_empty() && !l.eq_ignore_ascii_case(fdl_core::lang::PLAIN))
        .or_else(|| fdl_core::lang::detect(&text).map(str::to_string));
    let Some(detected) = detected else { return };
    let needs_change = matches!(core.kind_of(id), Some(BlockKind::Code { lang, .. }) if !lang.eq_ignore_ascii_case(&detected));
    if needs_change {
        core.checkpoint(crate::editor::core::EditKind::Other);
        if let Some(b) = core.block_mut(id)
            && let BlockKind::Code { lang, raw, .. } = &mut b.kind
        {
            *raw = false;
            *lang = detected;
        }
    }
}

struct CaretSnap {
    sel: Selection,
    block_sel: Option<core::BlockSel>,
    title: Option<RichText>,
    block: Option<Block>,
}

fn snapshot_caret(core: &Core) -> CaretSnap {
    let head = core.sel.head.block;
    CaretSnap {
        sel: core.sel,
        block_sel: core.block_sel,
        title: (head == TITLE).then(|| core.doc.title.clone()),
        block: (head != TITLE).then(|| core.block(head).cloned()).flatten(),
    }
}

fn history_scroll_intent(before: &CaretSnap, after: &Core) -> ScrollIntent {
    if before.sel != after.sel || before.block_sel != after.block_sel {
        return ScrollIntent::RevealCaret;
    }
    let head = after.sel.head.block;
    let unchanged = if head == TITLE {
        before.title.as_ref().is_some_and(|t| *t == after.doc.title)
    } else {
        before.block.as_ref().zip(after.block(head)).is_some_and(|(a, b)| {
            a.kind == b.kind && a.text == b.text && a.bg == b.bg && a.folded == b.folded
        })
    };
    if unchanged { ScrollIntent::PreserveViewport } else { ScrollIntent::RevealCaret }
}

fn snapshot_explicit_code_langs(
    core: &Core,
    explicit: &rustc_hash::FxHashSet<BlockId>,
) -> Vec<(BlockId, Option<String>)> {
    explicit
        .iter()
        .map(|&id| {
            let lang = match core.kind_of(id) {
                Some(BlockKind::Code { lang, .. }) => Some(lang.clone()),
                _ => None,
            };
            (id, lang)
        })
        .collect()
}

fn prune_explicit_code_langs(
    core: &Core,
    explicit: &mut rustc_hash::FxHashSet<BlockId>,
    before: &[(BlockId, Option<String>)],
) {
    for (id, prev) in before {
        let now = match core.kind_of(*id) {
            Some(BlockKind::Code { lang, .. }) => Some(lang.as_str()),
            _ => None,
        };
        if now.is_none() || now != prev.as_deref() {
            explicit.remove(id);
        }
    }
}

pub(super) fn switch_embed_view_in_core(core: &mut Core, id: BlockId, view: EmbedView) -> bool {
    let Some(mut embed) = core.block(id).and_then(Block::as_embed) else {
        return false;
    };
    if embed.view == view {
        return false;
    }
    core.checkpoint(core::EditKind::Other);
    core.break_coalescing();
    embed.view = view;
    if let Some(b) = core.block_mut(id) {
        b.set_embed(embed);
    }
    true
}

pub(super) fn resize_embed_height_in_core(core: &mut Core, id: BlockId, height: f32) -> bool {
    let Some(embed) = core.block(id).and_then(Block::as_embed) else {
        return false;
    };
    let clamped = super::embed::clamp_embed_height(height).round();
    if embed.height.is_some() && (embed.clamped_height() - clamped).abs() < 1. {
        return false;
    }
    core.checkpoint(core::EditKind::Other);
    core.break_coalescing();
    let updated = embed.with_height(clamped);
    if let Some(b) = core.block_mut(id) {
        b.set_embed(updated);
    }
    true
}

pub(super) fn embed_to_inline_in_core(core: &mut Core, id: BlockId, resolved_id: Option<&str>) -> bool {
    let Some(embed) = core.block(id).and_then(Block::as_embed) else {
        return false;
    };
    let link_block = super::embed::embed_to_link_block_with_id(&embed, resolved_id);
    core.checkpoint(core::EditKind::Other);
    core.break_coalescing();
    if let Some(b) = core.block_mut(id) {
        b.kind = link_block.kind;
        b.text = link_block.text;
    }
    core.block_sel = None;
    core.extra_sels.clear();
    core.sel = Selection::caret(Pos::new(id, super::core::EQUATION.len()));
    true
}

pub(super) fn inline_to_embed_in_core(core: &mut Core, pos: Pos, embed: EmbedBlock) -> Option<BlockId> {
    core.doc_link_at(pos)?;
    let obj_len = super::core::EQUATION.len();
    let only_link = pos.block != super::core::TITLE
        && core.block(pos.block).is_some_and(|b| b.children.is_empty())
        && core.text_of(pos.block).is_some_and(|rt| {
            let mut s = rt.text.clone();
            if pos.offset + obj_len <= s.len() {
                s.replace_range(pos.offset..pos.offset + obj_len, "");
            }
            s.trim().is_empty()
        });
    let block = Block::embed(embed);
    let nid = block.id;
    core.begin_group();
    core.checkpoint(core::EditKind::Other);
    core.break_coalescing();
    if only_link {
        core.insert_after(pos.block, block);
        core.delete_block(pos.block);
    } else {
        core.sel = Selection { anchor: pos, head: Pos::new(pos.block, pos.offset + obj_len) };
        core.delete_selection();
        core.insert_after(pos.block, block);
    }
    let after = core.ensure_paragraph_after(nid);
    core.sel = Selection::caret(Pos::new(after, 0));
    core.end_group();
    Some(nid)
}

impl Editor {
    pub fn set_embed_self_path(&mut self, path: Option<std::path::PathBuf>) {
        if let Some(p) = path {
            self.embeds.set_self_path(&p);
        }
    }

    pub(super) fn embed_library_root(&self, cx: &App) -> std::path::PathBuf {
        if let Some(st) = cx.try_global::<crate::shared_store::SharedStore>() {
            if !self.doc_id.is_empty()
                && let Some(p) = st.file_path(&self.doc_id)
                && let Some(k) = st.folder_of_path(&p)
                && let Some(top) = st.top_path(&k)
            {
                return top;
            }
            if let Some(dir) = self.doc_dir.as_deref()
                && let Some(k) = st.folder_of_path(dir)
                && let Some(top) = st.top_path(&k)
            {
                return top;
            }
        }
        crate::store::Store::active_dir()
    }

    pub(super) fn resolve_doc_link_embed_path(&self, doc_id: &str, cx: &App) -> Option<std::path::PathBuf> {
        let root = self.embed_library_root(cx);
        let store = cx.try_global::<crate::shared_store::SharedStore>();
        super::embed::resolve_embed_path_with_store(doc_id, self.doc_dir.as_deref(), &root, store)
    }

    fn resolve_embed_doc_id(&self, target: &str, cx: &App) -> Option<String> {
        let store = cx.try_global::<crate::shared_store::SharedStore>()?;
        if store.file_path(target).is_some() {
            return Some(target.to_string());
        }
        let root = self.embed_library_root(cx);
        let path = super::embed::resolve_embed_path_with_store(target, self.doc_dir.as_deref(), &root, Some(store))?;
        let key = store.folder_of_path(&path)?;
        let top = store.top_path(&key)?;
        let rel = path
            .strip_prefix(&top)
            .ok()?
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        store.listed(|tops| {
            tops.iter()
                .filter(|r| r.0 == key)
                .flat_map(|r| &r.1)
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
        })
    }

    fn embed_spec_for_doc_id(&self, doc_id: &str, title: &str, view: EmbedView, cx: &App) -> EmbedBlock {
        if self.markdown
            && let Some(path) = self.resolve_doc_link_embed_path(doc_id, cx)
        {
            let root = self.embed_library_root(cx);
            let rel = self
                .doc_dir
                .as_deref()
                .and_then(|d| path.strip_prefix(d).ok())
                .or_else(|| path.strip_prefix(&root).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|| doc_id.to_string());
            let rel_no_ext = rel
                .strip_suffix(".md")
                .or_else(|| rel.strip_suffix(".xml"))
                .or_else(|| rel.strip_suffix(".markdown"))
                .filter(|s| !s.is_empty())
                .unwrap_or(rel.as_str());
            let wiki = format!("![[{rel_no_ext}]]");
            let mut embed = EmbedBlock::new(rel, view).with_raw_wiki(wiki);
            if !title.trim().is_empty() {
                embed = embed.with_title(title);
            }
            return embed;
        }
        let mut embed = EmbedBlock::new(doc_id, view);
        if !title.trim().is_empty() {
            embed = embed.with_title(title);
        }
        embed
    }

    pub(super) fn sync_embeds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embeds.ancestors.is_empty()
            && !self.doc_id.is_empty()
            && let Some(p) = cx
                .try_global::<crate::shared_store::SharedStore>()
                .and_then(|s| s.file_path(&self.doc_id))
        {
            self.embeds.set_self_path(&p);
        }
        let entries_gen = cx
            .try_global::<crate::shared_store::SharedStore>()
            .map_or(0, |s| s.entries_gen());
        let key = (self.core.struct_gen, self.read_only, entries_gen);
        let prev = self.embeds.sync_key();
        if prev == Some(key) {
            return;
        }
        if prev.is_some_and(|(_, _, eg)| eg != entries_gen) {
            self.embeds.clear_summaries();
        }
        self.embeds.mark_synced(key);
        let mut items: Vec<(BlockId, EmbedBlock)> = Vec::new();
        self.core.doc.for_each_block(|b| {
            if let Some(embed) = b.as_embed() {
                items.push((b.id, embed));
            }
        });
        let live: std::collections::HashSet<BlockId> = items.iter().map(|(id, _)| *id).collect();
        self.embeds.retain_blocks(&live);
        if items.is_empty() {
            return;
        }
        let doc_dir = self.doc_dir.clone();
        let root = self.embed_library_root(cx);
        let read_only = self.read_only;
        for (id, embed) in items {
            self.embeds
                .sync_preview(id, &embed, doc_dir.as_deref(), &root, read_only, window, cx);
        }
    }

    pub fn save_embeds(&mut self, cx: &mut Context<Self>) {
        let root = self.embed_library_root(cx);
        if let Err(err) = self.embeds.save_all(&root, cx) {
            self.toast_kind(
                crate::ui::ToastKind::Error,
                &crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&err.to_string())),
                cx,
            );
        }
    }

    pub fn invalidate_embeds_cache(&mut self, cx: &mut Context<Self>) {
        self.save_embeds(cx);
        self.embeds.invalidate_cache();
        cx.notify();
    }

    pub fn has_aux_unsaved(&self, cx: &App) -> bool {
        self.has_unsaved_board_drawer(cx)
            || self.has_unsaved_table_editors(cx)
            || self.embeds.has_unsaved(cx)
    }

    pub fn sync_aux_locks(&mut self, cx: &mut Context<Self>) {
        self.sync_board_lock(cx);
        self.embeds.invalidate_sync();
        cx.notify();
    }

    pub fn close_locked_crypto_aux(&mut self, cx: &mut Context<Self>) {
        self.close_locked_crypto_board(cx);
        self.close_locked_crypto_tables(cx);
        self.embeds.invalidate_cache();
        cx.notify();
    }

    pub fn has_locked_encrypted_aux(&self, store: &crate::shared_store::SharedStore, cx: &App) -> bool {
        self.has_locked_encrypted_board(store, cx) || self.has_locked_encrypted_tables(store, cx)
    }

    pub(super) fn start_embed_height_drag(&mut self, id: BlockId, start_y: f32, start_h: f32, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.embeds.start_height_drag(id, start_y, start_h);
        cx.notify();
    }

    pub(super) fn embed_height_drag_to(&mut self, y: f32, cx: &mut Context<Self>) {
        if self.embeds.update_height_drag(y).is_some() {
            cx.notify();
        }
    }

    pub(super) fn end_embed_height_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, h)) = self.embeds.finish_height_drag() else { return };
        if resize_embed_height_in_core(&mut self.core, id, h) {
            self.changed_preserving_viewport(window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn embed_drag_overlay(&self) -> Option<AnyElement> {
        self.embeds.height_drag?;
        Some(
            deferred(div().id("embed-drag-overlay").absolute().inset_0().occlude().cursor(CursorStyle::ResizeUpDown))
                .with_priority(4)
                .into_any_element(),
        )
    }

    pub(super) fn handle_embed_action(&mut self, action: super::embed::EmbedAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            super::embed::EmbedAction::SwitchView(id, view) => {
                if !self.read_only {
                    if view == EmbedView::Preview
                        && let Some(embed) = self.core.block(id).and_then(Block::as_embed)
                    {
                        let root = self.embed_library_root(cx);
                        let store = cx.try_global::<crate::shared_store::SharedStore>();
                        if let Some(p) = super::embed::resolve_embed_path_with_store(
                            &embed.target,
                            self.doc_dir.as_deref(),
                            &root,
                            store,
                        ) && super::embed::is_embed_target_encrypted(&p)
                        {
                            return;
                        }
                    }
                    if switch_embed_view_in_core(&mut self.core, id, view) {
                        self.changed_preserving_viewport(window, cx);
                    }
                }
            }
            super::embed::EmbedAction::ConvertToLink(id) => {
                self.embed_to_inline(id, window, cx);
            }
            super::embed::EmbedAction::OpenTarget(_id, target, path) => {
                if let Some(did) = self.resolve_embed_doc_id(&target, cx) {
                    cx.emit(EditorEvent::OpenDoc(did));
                } else if let Some(p) = path {
                    cx.emit(EditorEvent::OpenPath(p));
                } else {
                    cx.emit(EditorEvent::OpenRelative(target));
                }
            }
            super::embed::EmbedAction::Delete(id) => {
                if !self.read_only && self.core.block(id).is_some_and(|b| b.as_embed().is_some()) {
                    self.core.select_block(id);
                    self.core.delete_selected_blocks();
                    self.changed_preserving_viewport(window, cx);
                }
            }
        }
    }

    pub(super) fn embed_to_inline(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let Some(embed) = self.core.block(id).and_then(Block::as_embed) else {
            return false;
        };
        let resolved_id = self.resolve_embed_doc_id(&embed.target, cx);
        if embed_to_inline_in_core(&mut self.core, id, resolved_id.as_deref()) {
            self.changed(window, cx);
            true
        } else {
            false
        }
    }

    pub(super) fn inline_to_embed(&mut self, pos: Pos, view: EmbedView, window: &mut Window, cx: &mut Context<Self>) -> Option<BlockId> {
        if self.read_only {
            return None;
        }
        let link = self.core.doc_link_at(pos)?;
        let effective_view = if view == EmbedView::Preview
            && self
                .resolve_doc_link_embed_path(&link.id, cx)
                .is_some_and(|p| super::embed::is_embed_target_encrypted(&p))
        {
            EmbedView::Card
        } else {
            view
        };
        let embed = self.embed_spec_for_doc_id(&link.id, &link.title, effective_view, cx);
        let nid = inline_to_embed_in_core(&mut self.core, pos, embed)?;
        window.focus(&self.focus, cx);
        self.changed(window, cx);
        Some(nid)
    }

    pub(super) fn insert_embed_doc(&mut self, doc: &super::links::DocRef, view: EmbedView, window: &mut Window, cx: &mut Context<Self>) -> Option<BlockId> {
        if self.read_only {
            return None;
        }
        let title = crate::settings::display_title(&doc.title).to_string();
        let block = if self.markdown {
            Block::embed(self.embed_spec_for_doc_id(&doc.id, &title, view, cx))
        } else {
            super::embed::create_embed_block(&doc.id, Some(&title), view)
        };
        let nid = self.core.insert_block(block);
        let after = self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(after, 0));
        window.focus(&self.focus, cx);
        self.changed(window, cx);
        Some(nid)
    }
}

#[cfg(test)]
mod marquee_tests {
    use super::clamp_marquee_box;
    use gpui::{Bounds, point, px};

    #[test]
    fn clamp_marquee_box_stays_inside_editor_viewport() {
        let view = Bounds::from_corners(point(px(260.), px(48.)), point(px(1200.), px(800.)));
        let b = clamp_marquee_box(point(px(300.), px(200.)), point(px(80.), px(10.)), view);
        assert_eq!(b.left(), px(260.));
        assert_eq!(b.right(), px(300.));
        assert_eq!(b.top(), px(48.));
        assert_eq!(b.bottom(), px(200.));
        let inside = clamp_marquee_box(point(px(320.), px(100.)), point(px(350.), px(300.)), view);
        assert_eq!(inside, Bounds::from_corners(point(px(320.), px(100.)), point(px(350.), px(300.))));
        let scrolled = clamp_marquee_box(point(px(320.), px(-50.)), point(px(340.), px(250.)), view);
        assert_eq!(scrolled.top(), px(48.));
        assert_eq!(scrolled.bottom(), px(250.));
    }

    #[test]
    fn receive_document_carry_generations_is_monotonic_and_keeps_dirty_log_contiguous() {
        let doc_a = crate::docxml::parse("<title>A</title>\n<p>hello</p>\n").unwrap();
        let doc_b = crate::docxml::parse("<title>B</title>\n<p>world</p>\n").unwrap();
        let mut prev = super::Core::new(doc_a);
        let p0 = prev.doc.blocks[0].id;
        for _ in 0..8 {
            prev.sel = super::Selection::caret(super::Pos::new(p0, 0));
            prev.insert_text("x");
        }
        prev.enter();
        assert!(prev.display_gen > 8 && prev.struct_gen >= 1);

        let mut next = super::Core::new(doc_b);
        assert_eq!(next.display_gen, 0);
        next.adopt_generations_after(&prev);

        assert!(next.generation > prev.generation);
        assert!(next.display_gen > prev.display_gen);
        assert!(next.struct_gen > prev.struct_gen);
        assert!(next.eq_gen > prev.eq_gen);
        assert!(next.toc_gen > prev.toc_gen);
        assert!(next.comment_gen > prev.comment_gen);
        assert_eq!(next.dirty_text_log_since(next.display_gen), Some(&[][..]));

        let base = next.display_gen;
        let b0 = next.doc.blocks[0].id;
        next.sel = super::Selection::caret(super::Pos::new(b0, 0));
        next.insert_text("y");
        assert_eq!(next.display_gen, base + 1);
        assert_eq!(next.dirty_text_log_since(base), Some(&[(base + 1, b0)][..]));
    }

    #[test]
    fn set_title_clamps_selection_to_utf8_char_boundary() {
        let sel = super::Selection {
            anchor: super::Pos::new(super::TITLE, 2),
            head: super::Pos::new(super::TITLE, 5),
        };
        let clamped = super::clamp_title_selection(sel, "中文");
        assert_eq!(clamped.anchor.offset, 0);
        assert_eq!(clamped.head.offset, 3);
        assert!("中文".is_char_boundary(clamped.anchor.offset));
        assert!("中文".is_char_boundary(clamped.head.offset));

        let body_id = crate::model::BlockId(42);
        let mixed = super::Selection {
            anchor: super::Pos::new(super::TITLE, 99),
            head: super::Pos::new(body_id, 17),
        };
        let clamped_mixed = super::clamp_title_selection(mixed, "中");
        assert_eq!(clamped_mixed.anchor, super::Pos::new(super::TITLE, 3));
        assert_eq!(clamped_mixed.head, super::Pos::new(body_id, 17));
    }

    #[test]
    fn composition_range_single_source_of_truth_lifecycle() {
        let doc = crate::docxml::parse("<title>T</title>\n<p>hello</p>\n").unwrap();
        let mut core = super::Core::new(doc);
        let b0 = core.doc.blocks[0].id;
        assert_eq!(core.composition_range(), None);

        core.preview_composition(b0, 5..5, "nihao", None);
        assert_eq!(core.composition_range(), Some((b0, 5..10)));
        assert_eq!(core.doc.blocks[0].text.text, "hellonihao");
        assert_eq!(core.committed_doc().blocks[0].text.text, "hello");

        core.cancel_composition();
        assert_eq!(core.composition_range(), None);
        assert_eq!(core.doc.blocks[0].text.text, "hello");
        assert_eq!(core.committed_doc().blocks[0].text.text, "hello");

        core.preview_composition(b0, 5..5, "世界", None);
        assert_eq!(core.composition_range(), Some((b0, 5..11)));
        assert_eq!(core.committed_doc().blocks[0].text.text, "hello");
        assert!(core.finish_composition());
        assert_eq!(core.composition_range(), None);
        assert_eq!(core.committed_doc().blocks[0].text.text, "hello世界");
    }

    #[test]
    fn uncommitted_preedit_never_leaks_to_save_or_export() {
        let dir = fdl_core::vfs::TestDir::new("omn-ime-export-save");
        let mut store = crate::store::Store::open_at(dir.to_path_buf()).unwrap();
        let initial = crate::docxml::parse("<title>Draft</title>\n<p>hello</p>\n").unwrap();
        let id = store.create_from(&initial).unwrap();
        let mut core = super::Core::new(initial);
        let b0 = core.doc.blocks[0].id;
        core.preview_composition(b0, 5..5, "PREEDIT_LEAK", None);
        assert!(core.doc.blocks[0].text.text.contains("PREEDIT_LEAK"));

        let committed = core.committed_doc().into_owned();
        assert!(!committed.blocks[0].text.text.contains("PREEDIT_LEAK"));
        assert!(!crate::docxml::serialize(&committed).contains("PREEDIT_LEAK"));

        store.save_editor(&id, &committed).unwrap();
        let disk = std::fs::read_to_string(store.file_path(&id).unwrap()).unwrap();
        assert!(!disk.contains("PREEDIT_LEAK"), "saved file leaked IME preedit: {disk}");

        let md_path = dir.join("exported.md");
        crate::markdown::export_to(&committed, &md_path, &[], false, dir.as_ref()).unwrap();
        let md = std::fs::read_to_string(&md_path).unwrap();
        assert!(!md.contains("PREEDIT_LEAK"), "markdown export leaked IME preedit: {md}");

        let html = crate::html::to_html(&committed, &crate::html::Options { sub_pages: &[], style: crate::themes::active(), library: Some(dir.as_ref()) });
        assert!(!html.contains("PREEDIT_LEAK"), "html export leaked IME preedit");
    }

    #[test]
    fn set_lang_preserves_viewport_and_remembers_defaults() {
        let _guard = fdl_core::model::CodeDefaultsGuard::isolate();

        let doc = crate::docxml::parse("<title>Doc</title>\n<p>Top paragraph</p>\n<pre lang=\"markdown\"><code># Hello</code></pre>\n").unwrap();
        let mut core = super::Core::new(doc);
        let top = core.doc.blocks[0].id;
        let code_id = core.doc.blocks[1].id;
        core.sel = super::Selection::caret(super::Pos::new(top, 3));

        let mut explicit = rustc_hash::FxHashSet::default();
        let mut last_lang = crate::settings::last_code_lang();
        let mut autoscroll = true;
        let mut reveal = Some((crate::editor::render::Reveal::Caret, 0));

        let intent = super::apply_set_lang(&mut core, &mut explicit, &mut last_lang, code_id, "Plain Text");
        super::apply_scroll_intent(intent, &mut autoscroll, &mut reveal);

        assert_eq!(intent, super::ScrollIntent::PreserveViewport);
        assert!(!autoscroll, "set_lang must never trigger RevealCaret autoscroll");
        assert!(reveal.is_none(), "set_lang must cancel stale Reveal::Caret");
        assert_eq!(core.sel.head, super::Pos::new(top, 3), "caret at another block must remain untouched");
        assert!(explicit.contains(&code_id));
        assert_eq!(last_lang, "Plain Text");

        let _ = super::apply_set_lang(&mut core, &mut explicit, &mut last_lang, code_id, "Bash");
        crate::settings::remember_code_wrap(true);
        assert_eq!(crate::settings::last_code_lang(), "Bash");
        assert!(matches!(
            crate::editor::menus::code_block(&last_lang),
            crate::model::BlockKind::Code { lang, wrap: true, .. } if lang == "Bash"
        ));

        crate::settings::remember_code_lang("Rust");
        assert!(matches!(
            crate::model::BlockKind::new_code(None),
            crate::model::BlockKind::Code { lang, wrap: true, .. } if lang == "Rust"
        ), "parked editors reading BlockKind::new_code(None) must see cross-tab language updates");
    }

    #[test]
    fn paste_autodetects_code_lang_without_fighting_explicit_override() {
        let _guard = fdl_core::model::CodeDefaultsGuard::isolate();
        let doc = crate::docxml::parse("<title>Doc</title>\n<pre lang=\"plaintext\"><code></code></pre>\n<pre lang=\"python\"><code></code></pre>\n").unwrap();
        let mut core = super::Core::new(doc);
        let auto_id = core.doc.blocks[0].id;
        let manual_id = core.doc.blocks[1].id;
        let mut explicit = rustc_hash::FxHashSet::default();
        explicit.insert(manual_id);

        core.sel = super::Selection::caret(super::Pos::new(auto_id, 0));
        super::autodetect_code_lang_in(&mut core, Some(auto_id), Some("Rust".into()));
        assert!(
            matches!(core.kind_of(auto_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "Plain Text"),
            "empty code block must ignore hint when nothing was pasted"
        );

        let target = super::code_paste_detect_target_in(&core, &explicit, auto_id);
        assert_eq!(target, Some(auto_id));
        core.begin_group();
        core.paste_text("curl -fsSL https://example.com/install.sh | sh\ngit status");
        super::autodetect_code_lang_in(&mut core, target, None);
        core.end_group();
        assert!(matches!(core.kind_of(auto_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "Bash"));

        assert!(core.undo());
        assert_eq!(core.text_of(auto_id).unwrap().text, "");
        assert!(
            matches!(core.kind_of(auto_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "Plain Text"),
            "single undo must revert both pasted text and auto-detected language"
        );
        assert!(core.redo());
        assert!(matches!(core.kind_of(auto_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "Bash"));

        let len = core.len_of(auto_id);
        core.sel = super::Selection { anchor: super::Pos::new(auto_id, 0), head: super::Pos::new(auto_id, len) };
        let target2 = super::code_paste_detect_target_in(&core, &explicit, auto_id);
        assert_eq!(target2, Some(auto_id));
        core.begin_group();
        core.paste_text("SELECT id, name FROM users WHERE active = 1;");
        super::autodetect_code_lang_in(&mut core, target2, None);
        core.end_group();
        assert!(matches!(core.kind_of(auto_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "SQL"));

        core.sel = super::Selection::caret(super::Pos::new(manual_id, 0));
        let skipped = super::code_paste_detect_target_in(&core, &explicit, manual_id);
        assert_eq!(skipped, None, "explicitly chosen language must not be auto-overridden");
        core.paste_text("git status && docker ps");
        super::autodetect_code_lang_in(&mut core, skipped, None);
        assert!(matches!(core.kind_of(manual_id), Some(crate::model::BlockKind::Code { lang, .. }) if lang == "Python"));

        let html_hint = crate::paste::html_code_lang("<pre class=\"language-rust\"><code>fn main() {}</code></pre>");
        assert_eq!(html_hint.as_deref(), Some("Rust"));
    }

    #[test]
    fn undo_after_offscreen_set_lang_preserves_viewport_and_prunes_explicit_lang() {
        let _guard = fdl_core::model::CodeDefaultsGuard::isolate();
        let doc = crate::docxml::parse("<title>Doc</title>\n<p>Top paragraph</p>\n<pre lang=\"plaintext\"><code></code></pre>\n").unwrap();
        let mut core = super::Core::new(doc);
        let top = core.doc.blocks[0].id;
        let code_id = core.doc.blocks[1].id;
        core.sel = super::Selection::caret(super::Pos::new(top, 3));

        let mut explicit = rustc_hash::FxHashSet::default();
        let mut last_lang = crate::settings::last_code_lang();
        let _ = super::apply_set_lang(&mut core, &mut explicit, &mut last_lang, code_id, "Python");
        assert!(explicit.contains(&code_id));

        let snap = super::snapshot_caret(&core);
        let explicit_before = super::snapshot_explicit_code_langs(&core, &explicit);
        assert!(core.undo());
        super::prune_explicit_code_langs(&core, &mut explicit, &explicit_before);
        assert_eq!(super::history_scroll_intent(&snap, &core), super::ScrollIntent::PreserveViewport);
        assert!(!explicit.contains(&code_id), "undoing explicit set_lang must re-enable paste autodetect");

        let snap_redo = super::snapshot_caret(&core);
        assert!(core.redo());
        assert_eq!(super::history_scroll_intent(&snap_redo, &core), super::ScrollIntent::PreserveViewport);

        core.insert_text("!");
        let snap_edit = super::snapshot_caret(&core);
        assert!(core.undo());
        assert_eq!(super::history_scroll_intent(&snap_edit, &core), super::ScrollIntent::RevealCaret);
    }

    #[test]
    fn editor_escape_prioritizes_transient_ui_vim_selections_and_focus_before_dismiss() {
        use super::{EditorEscapeAction as A, EditorEscapeState as S, resolve_editor_escape};

        let clean = S::default();
        assert_eq!(resolve_editor_escape(clean), A::DismissDoc);

        assert_eq!(resolve_editor_escape(S { md_code_previewable: true, ..clean }), A::HoldMarkdownPreview);
        assert_eq!(resolve_editor_escape(S { focus_mode: true, md_code_previewable: true, ..clean }), A::LeaveFocus);
        assert_eq!(resolve_editor_escape(S { focus_mode: true, ..clean }), A::LeaveFocus);
        assert_eq!(resolve_editor_escape(S { focus_mode: true, has_selection: true, ..clean }), A::CollapseSelection);
        assert_eq!(resolve_editor_escape(S { focus_mode: true, find: true, ..clean }), A::CloseFind);
        assert_eq!(resolve_editor_escape(S { focus_mode: true, composing: true, ..clean }), A::CancelComposing);

        assert_eq!(resolve_editor_escape(S { vim_enabled: true, vim_transient: true, focus_mode: true, ..clean }), A::VimNormal);
        assert_eq!(resolve_editor_escape(S { vim_enabled: true, vim_transient: true, md_code_previewable: true, ..clean }), A::VimNormal);
        assert_eq!(resolve_editor_escape(S { vim_enabled: true, vim_transient: false, md_code_previewable: true, ..clean }), A::HoldMarkdownPreview);
        assert_eq!(resolve_editor_escape(S { vim_enabled: true, vim_transient: false, focus_mode: true, ..clean }), A::LeaveFocus);
        assert_eq!(resolve_editor_escape(S { vim_enabled: true, vim_transient: false, ..clean }), A::DismissDoc);

        assert_eq!(resolve_editor_escape(S { block_mode: true, has_selection: true, ..clean }), A::ClearBlockSel);
        assert_eq!(resolve_editor_escape(S { cell_sel: true, block_mode: true, ..clean }), A::ClearCellSel);
        assert_eq!(resolve_editor_escape(S { comment_overlay: true, cell_sel: true, ..clean }), A::CloseCommentOverlay);
        assert_eq!(resolve_editor_escape(S { find: true, comment_overlay: true, ..clean }), A::CloseFind);
        assert_eq!(resolve_editor_escape(S { slash_or_menu: true, find: true, ..clean }), A::CloseSlashOrMenu);
        assert_eq!(resolve_editor_escape(S { mention: true, slash_or_menu: true, ..clean }), A::CloseMention);
        assert_eq!(resolve_editor_escape(S { inline_popup: true, mention: true, ..clean }), A::CloseInlinePopup);

        use super::{EditorEscapeStep as P, resolve_editor_escape_with_pro};
        assert_eq!(resolve_editor_escape_with_pro(S { inline_popup: true, ..clean }, true, true, true), P::Base(A::CloseInlinePopup));
        assert_eq!(resolve_editor_escape_with_pro(S { mention: true, ..clean }, true, true, true), P::CloseAiRewrite);
        assert_eq!(resolve_editor_escape_with_pro(S { slash_or_menu: true, ..clean }, false, true, true), P::Base(A::CloseSlashOrMenu));
        assert_eq!(resolve_editor_escape_with_pro(S { find: true, ..clean }, false, true, true), P::CancelFormatPainter);
        assert_eq!(resolve_editor_escape_with_pro(S { block_mode: true, ..clean }, false, false, true), P::Base(A::ClearBlockSel));
        assert_eq!(resolve_editor_escape_with_pro(S { has_selection: true, ..clean }, false, false, true), P::ClearExtraCursors);
        assert_eq!(resolve_editor_escape_with_pro(clean, false, false, true), P::ClearExtraCursors);
        assert_eq!(resolve_editor_escape_with_pro(clean, false, true, false), P::CancelFormatPainter);
        assert_eq!(resolve_editor_escape_with_pro(clean, true, false, false), P::CloseAiRewrite);
        assert_eq!(resolve_editor_escape(S { cropping: true, inline_popup: true, ..clean }), A::CancelCrop);
        assert_eq!(resolve_editor_escape(S { table_block_open: true, cropping: true, ..clean }), A::CloseTableBlock);
        assert_eq!(resolve_editor_escape(S { board_block_open: true, table_block_open: true, ..clean }), A::CloseBoardBlock);
        assert_eq!(resolve_editor_escape(S { lightbox: true, board_block_open: true, ..clean }), A::CloseLightbox);
        assert_eq!(resolve_editor_escape(S { history_or_preview: true, lightbox: true, ..clean }), A::HistoryEscape);
        assert_eq!(resolve_editor_escape(S { menu_holds_keys: true, history_or_preview: true, ..clean }), A::CloseMenu);
    }

    #[test]
    fn escape_markdown_preview_hold_vim_and_menu_transitions() {
        use super::{EditorEscapeAction as A, EditorEscapeState as S, ScrollIntent, escape_scroll_intent, md_preview_escape_target_in, resolve_editor_escape};

        let doc = crate::docxml::parse(
            "<title>Doc</title>\n\
             <pre lang=\"markdown\"><code># Heading\n\nBody</code></pre>\n\
             <pre lang=\"markdown\" view=\"code\"><code># Forced Source</code></pre>\n\
             <pre lang=\"markdown\"><code>[ref]: https://example.com</code></pre>\n\
             <pre lang=\"rust\"><code>fn main() {}</code></pre>\n",
        )
        .unwrap();
        let mut core = super::Core::new(doc);
        let md_id = core.doc.blocks[0].id;
        let forced_source_id = core.doc.blocks[1].id;
        let unparseable_id = core.doc.blocks[2].id;
        let rust_id = core.doc.blocks[3].id;
        assert!(matches!(core.kind_of(forced_source_id), Some(crate::model::BlockKind::Code { show_code: true, .. })));

        core.sel = super::Selection::caret(super::Pos::new(md_id, 0));
        let mut hold = None;
        let clean = S::default();

        assert_eq!(md_preview_escape_target_in(&core, false, hold), Some(md_id));
        let first = resolve_editor_escape(S { md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(), ..clean });
        assert_eq!(first, A::HoldMarkdownPreview);
        hold = Some(md_id);
        assert_eq!(escape_scroll_intent(first, false, true), ScrollIntent::PreserveViewport);

        let menu_while_held = resolve_editor_escape(S {
            slash_or_menu: true,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(menu_while_held, A::CloseSlashOrMenu);
        assert_eq!(escape_scroll_intent(menu_while_held, true, true), ScrollIntent::PreserveViewport);

        let second = resolve_editor_escape(S { md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(), ..clean });
        assert_eq!(second, A::DismissDoc);

        let vim_hold_insert = resolve_editor_escape(S {
            vim_enabled: true,
            vim_transient: true,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(vim_hold_insert, A::VimNormal);
        assert_eq!(escape_scroll_intent(vim_hold_insert, true, true), ScrollIntent::PreserveViewport);

        let vim_hold_normal = resolve_editor_escape(S {
            vim_enabled: true,
            vim_transient: false,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(vim_hold_normal, A::DismissDoc);

        hold = None;
        let vim_edit_insert = resolve_editor_escape(S {
            vim_enabled: true,
            vim_transient: true,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(vim_edit_insert, A::VimNormal);
        assert_eq!(escape_scroll_intent(vim_edit_insert, false, false), ScrollIntent::RevealCaret);

        let vim_edit_normal = resolve_editor_escape(S {
            vim_enabled: true,
            vim_transient: false,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(vim_edit_normal, A::HoldMarkdownPreview);
        hold = Some(md_id);
        assert_eq!(escape_scroll_intent(vim_edit_normal, false, true), ScrollIntent::PreserveViewport);

        let vim_after_hold = resolve_editor_escape(S {
            vim_enabled: true,
            vim_transient: false,
            md_code_previewable: md_preview_escape_target_in(&core, false, hold).is_some(),
            ..clean
        });
        assert_eq!(vim_after_hold, A::DismissDoc);

        assert_eq!(md_preview_escape_target_in(&core, true, None), None);
        core.select_block(md_id);
        assert_eq!(md_preview_escape_target_in(&core, false, None), None);
        core.clear_block_sel();
        assert_eq!(md_preview_escape_target_in(&core, false, None), Some(md_id));
        core.set_code_folded(md_id, true);
        assert_eq!(md_preview_escape_target_in(&core, false, None), None);
        core.set_code_folded(md_id, false);
        for non_previewable in [forced_source_id, unparseable_id, rust_id] {
            core.sel = super::Selection::caret(super::Pos::new(non_previewable, 0));
            assert_eq!(md_preview_escape_target_in(&core, false, None), None);
            assert_eq!(resolve_editor_escape(S { md_code_previewable: false, ..clean }), A::DismissDoc);
        }

        assert_eq!(escape_scroll_intent(A::CloseMention, true, false), ScrollIntent::RevealCaret);
        assert_eq!(escape_scroll_intent(A::CollapseSelection, false, true), ScrollIntent::RevealCaret);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EditorEscapeState {
    pub menu_holds_keys: bool,
    pub history_or_preview: bool,
    pub lightbox: bool,
    pub board_block_open: bool,
    pub table_block_open: bool,
    pub cropping: bool,
    pub inline_popup: bool,
    pub mention: bool,
    pub slash_or_menu: bool,
    pub find: bool,
    pub comment_overlay: bool,
    pub cell_sel: bool,
    pub block_mode: bool,
    pub vim_enabled: bool,
    pub vim_transient: bool,
    pub composing: bool,
    pub has_selection: bool,
    pub focus_mode: bool,
    pub md_code_previewable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorEscapeAction {
    CloseMenu,
    HistoryEscape,
    CloseLightbox,
    CloseBoardBlock,
    CloseTableBlock,
    CancelCrop,
    CloseInlinePopup,
    CloseMention,
    CloseSlashOrMenu,
    CloseFind,
    CloseCommentOverlay,
    ClearCellSel,
    ClearBlockSel,
    VimNormal,
    CancelComposing,
    CollapseSelection,
    LeaveFocus,
    HoldMarkdownPreview,
    DismissDoc,
}

pub(crate) fn resolve_editor_escape(state: EditorEscapeState) -> EditorEscapeAction {
    if state.menu_holds_keys {
        EditorEscapeAction::CloseMenu
    } else if state.history_or_preview {
        EditorEscapeAction::HistoryEscape
    } else if state.lightbox {
        EditorEscapeAction::CloseLightbox
    } else if state.board_block_open {
        EditorEscapeAction::CloseBoardBlock
    } else if state.table_block_open {
        EditorEscapeAction::CloseTableBlock
    } else if state.cropping {
        EditorEscapeAction::CancelCrop
    } else if state.inline_popup {
        EditorEscapeAction::CloseInlinePopup
    } else if state.mention {
        EditorEscapeAction::CloseMention
    } else if state.slash_or_menu {
        EditorEscapeAction::CloseSlashOrMenu
    } else if state.find {
        EditorEscapeAction::CloseFind
    } else if state.comment_overlay {
        EditorEscapeAction::CloseCommentOverlay
    } else if state.cell_sel {
        EditorEscapeAction::ClearCellSel
    } else if state.block_mode {
        EditorEscapeAction::ClearBlockSel
    } else if state.vim_enabled && state.vim_transient {
        EditorEscapeAction::VimNormal
    } else if !state.vim_enabled && state.composing {
        EditorEscapeAction::CancelComposing
    } else if !state.vim_enabled && state.has_selection {
        EditorEscapeAction::CollapseSelection
    } else if state.focus_mode {
        EditorEscapeAction::LeaveFocus
    } else if state.md_code_previewable {
        EditorEscapeAction::HoldMarkdownPreview
    } else {
        EditorEscapeAction::DismissDoc
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorEscapeStep {
    Base(EditorEscapeAction),
    CloseAiRewrite,
    CancelFormatPainter,
    ClearExtraCursors,
}

pub(crate) fn resolve_editor_escape_with_pro(
    state: EditorEscapeState,
    ai_rewrite: bool,
    format_painter: bool,
    extra_cursors: bool,
) -> EditorEscapeStep {
    let base = resolve_editor_escape(state);
    if ai_rewrite
        && !matches!(
            base,
            EditorEscapeAction::CloseMenu
                | EditorEscapeAction::HistoryEscape
                | EditorEscapeAction::CloseLightbox
                | EditorEscapeAction::CloseBoardBlock
                | EditorEscapeAction::CloseTableBlock
                | EditorEscapeAction::CancelCrop
                | EditorEscapeAction::CloseInlinePopup
        )
    {
        return EditorEscapeStep::CloseAiRewrite;
    }
    if format_painter
        && !matches!(
            base,
            EditorEscapeAction::CloseMenu
                | EditorEscapeAction::HistoryEscape
                | EditorEscapeAction::CloseLightbox
                | EditorEscapeAction::CloseBoardBlock
                | EditorEscapeAction::CloseTableBlock
                | EditorEscapeAction::CancelCrop
                | EditorEscapeAction::CloseInlinePopup
                | EditorEscapeAction::CloseMention
                | EditorEscapeAction::CloseSlashOrMenu
        )
    {
        return EditorEscapeStep::CancelFormatPainter;
    }
    if extra_cursors
        && matches!(
            base,
            EditorEscapeAction::VimNormal
                | EditorEscapeAction::CancelComposing
                | EditorEscapeAction::CollapseSelection
                | EditorEscapeAction::LeaveFocus
                | EditorEscapeAction::HoldMarkdownPreview
                | EditorEscapeAction::DismissDoc
        )
    {
        return EditorEscapeStep::ClearExtraCursors;
    }
    EditorEscapeStep::Base(base)
}

pub(super) fn clamp_code_viewport_x(x: Pixels, viewport: Bounds<Pixels>) -> Pixels {
    x.clamp(viewport.left(), viewport.right())
}

pub(super) fn line_range_at(text: &str, offset: usize) -> Range<usize> {
    let off = text.floor_char_boundary(offset.min(text.len()));
    let (start, end) = fdl_core::editor::vim::line_bounds(text, off);
    start..end
}

pub(super) fn hard_line_range(text: &str, line_idx: usize) -> Option<Range<usize>> {
    let mut start = 0usize;
    for (i, part) in text.split('\n').enumerate() {
        let end = start + part.len();
        if i == line_idx {
            return Some(start..end);
        }
        start = end + 1;
    }
    None
}

pub(super) fn click_selection_range(text: &str, offset: usize, click_count: usize, is_code: bool) -> Option<Range<usize>> {
    if text.is_empty() || click_count < 2 {
        return None;
    }
    let off = text.floor_char_boundary(offset.min(text.len()));
    let multiline = text.contains('\n');
    match click_count {
        2 => {
            if is_code && (multiline || off == text.len() || text.as_bytes().get(off) == Some(&b'\n')) {
                Some(line_range_at(text, off))
            } else {
                Some(core::word_at(text, off))
            }
        }
        3 if multiline => Some(line_range_at(text, off)),
        _ => Some(0..text.len()),
    }
}

pub(super) fn code_hscroll_drag_step(
    at_x: f32,
    left: f32,
    right: f32,
    offset_x: f32,
    max_x: f32,
    dt: f32,
) -> (bool, f32) {
    let width = right - left;
    if width <= 0. || max_x <= 0. {
        return (false, offset_x);
    }
    let edge = 24f32.min(width * 0.25);
    let speed_for = |depth: f32| -> f32 {
        if depth <= 1. {
            180. + depth * 300.
        } else {
            (480. + (depth - 1.) * 360.).min(1200.)
        }
    };
    if at_x < left + edge && offset_x < 0. {
        let depth = ((left + edge - at_x) / edge).max(0.);
        let next = (offset_x + speed_for(depth) * dt).clamp(-max_x, 0.);
        return (true, next);
    }
    if at_x > right - edge && offset_x > -max_x {
        let depth = ((at_x - (right - edge)) / edge).max(0.);
        let next = (offset_x - speed_for(depth) * dt).clamp(-max_x, 0.);
        return (true, next);
    }
    (false, offset_x)
}

#[cfg(test)]
mod code_hscroll_tests {
    use super::{clamp_code_viewport_x, code_hscroll_drag_step};
    use crate::editor::core::{Core, Pos, Selection};
    use crate::model::{Block, BlockKind, Document, RichText};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn unwrapped_code_drag_autoscrolls_and_selects_beyond_viewport_width() {
        let long_line = (0..120).map(|i| format!("tok{i:03}_")).collect::<String>();
        let code_block = Block::new(
            BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true },
            RichText::plain(&long_line),
        );
        let id = code_block.id;
        let mut core = Core::new(Document { title: RichText::plain("T"), blocks: vec![code_block], ..Default::default() });

        let char_w = 10.0f32;
        let content_w = long_line.len() as f32 * char_w;
        let viewport = Bounds::new(point(px(100.), px(100.)), size(px(400.), px(24.)));
        let max_x = (content_w + 8. - 400.).max(0.);
        let mut offset_x = 0.0f32;

        let index_at = |x: f32, off_x: f32| -> usize {
            let clamped = f32::from(clamp_code_viewport_x(px(x), viewport));
            let local_x = (clamped - (100. + off_x)).max(0.);
            ((local_x / char_w).round() as usize).min(long_line.len())
        };
        let start = index_at(120., offset_x);
        core.sel = Selection::caret(Pos::new(id, start));
        core.sel.head = Pos::new(id, index_at(560., offset_x));
        let initial_selected_len = core.copied().unwrap().0.len();
        assert!(initial_selected_len < long_line.len() / 2, "initial visible slice should be partial: {initial_selected_len}");

        let mut frames = 0;
        loop {
            let (can_scroll, next_x) = code_hscroll_drag_step(560., 100., 500., offset_x, max_x, 0.05);
            offset_x = next_x;
            core.sel.head = Pos::new(id, index_at(560., offset_x));
            if !can_scroll {
                break;
            }
            frames += 1;
            assert!(frames < 500, "drag autoscroll must converge");
        }
        assert!((offset_x + max_x).abs() < 0.01);
        assert_eq!(core.copied().unwrap().0, &long_line[start..]);

        core.sel = Selection::caret(Pos::new(id, long_line.len()));
        let mut back_frames = 0;
        loop {
            let (can_scroll, next_x) = code_hscroll_drag_step(60., 100., 500., offset_x, max_x, 0.05);
            offset_x = next_x;
            core.sel.head = Pos::new(id, index_at(60., offset_x));
            if !can_scroll {
                break;
            }
            back_frames += 1;
            assert!(back_frames < 500, "left drag autoscroll must converge");
        }
        assert!(offset_x.abs() < 0.01);
        assert_eq!(core.copied().unwrap().0, long_line);
    }
}

#[cfg(test)]
mod wave3_wiring_tests {
    use super::{
        EditorEscapeAction, EditorEscapeState, EditorEscapeStep, ScrollIntent, embed_to_inline_in_core,
        escape_step_scroll_intent, inline_to_embed_in_core, md_preview_escape_target_in,
        resize_embed_height_in_core, resolve_editor_escape_with_pro, switch_embed_view_in_core,
    };
    use crate::editor::core::{Core, Pos, Selection};
    use crate::editor::embed::{EmbedUi, slash_embed_item};
    use crate::editor::menus::{SLASH_ITEMS, SlashKind, filter_slash};
    use crate::editor::render::tight_markdown_tail_blocks;
    use crate::model::{
        Block, Document, EMBED_MAX_HEIGHT, EMBED_MIN_HEIGHT, EmbedBlock, EmbedView, InlineDocLink, RichText,
    };

    #[test]
    fn embed_slash_view_switch_resize_inline_round_trip_and_recursion_guard() {
        let (title_zh, title_en, aliases) = slash_embed_item();
        assert!(!title_zh.is_empty() && !title_en.is_empty());
        assert!(aliases.contains(&"embed"));
        let by_alias = filter_slash("embed");
        assert!(by_alias.iter().any(|&i| SLASH_ITEMS[i].kind == SlashKind::Embed));
        let by_wiki = filter_slash("![[");
        assert!(by_wiki.iter().any(|&i| SLASH_ITEMS[i].kind == SlashKind::Embed));

        let mut core = Core::new(Document { blocks: vec![Block::text("")], ..Default::default() });
        let first_id = core.doc.blocks[0].id;
        core.sel = Selection::caret(Pos::new(first_id, 0));
        let link_pos = core
            .insert_doc_link(&InlineDocLink { id: "doc-plan".into(), title: "Plan".into() })
            .expect("insert @doc mention");
        assert_eq!(core.doc_link_at(link_pos).unwrap().id, "doc-plan");

        let spec = EmbedBlock::new("Plan.md", EmbedView::Card).with_title("Plan");
        let embed_id = inline_to_embed_in_core(&mut core, link_pos, spec).expect("convert @doc to embed");
        assert_eq!(core.block(embed_id).and_then(|b| b.as_embed()).unwrap().view, EmbedView::Card);

        assert!(core.undo());
        assert!(core.doc_link_at(link_pos).is_some());
        assert!(core.redo());

        assert!(switch_embed_view_in_core(&mut core, embed_id, EmbedView::Preview));
        assert_eq!(core.block(embed_id).and_then(|b| b.as_embed()).unwrap().view, EmbedView::Preview);
        assert!(core.undo());
        assert_eq!(core.block(embed_id).and_then(|b| b.as_embed()).unwrap().view, EmbedView::Card);
        assert!(core.redo());

        assert!(resize_embed_height_in_core(&mut core, embed_id, 9999.));
        assert_eq!(core.block(embed_id).and_then(|b| b.as_embed()).unwrap().height, Some(EMBED_MAX_HEIGHT));
        assert!(resize_embed_height_in_core(&mut core, embed_id, 10.));
        assert_eq!(core.block(embed_id).and_then(|b| b.as_embed()).unwrap().height, Some(EMBED_MIN_HEIGHT));

        assert!(embed_to_inline_in_core(&mut core, embed_id, Some("doc-plan")));
        let restored_id = core.doc.blocks[0].id;
        let restored_link = core.doc_link_at(Pos::new(restored_id, 0)).expect("restored @doc link");
        assert_eq!(restored_link.id, "doc-plan");
        assert_eq!(restored_link.title, "Plan");
        assert!(core.undo());
        assert!(core.block(embed_id).and_then(|b| b.as_embed()).is_some());

        let dir = fdl_core::vfs::TestDir::new("omn-wave3-embed-guard");
        let a = dir.join("A.md");
        let b = dir.join("B.md");
        std::fs::write(&a, "# A\n").unwrap();
        std::fs::write(&b, "# B\n").unwrap();
        let mut root_ui = EmbedUi::default();
        root_ui.set_self_path(&a);
        assert!(!root_ui.allows_preview(Some(&a)));
        assert!(root_ui.allows_preview(Some(&b)));
        let (depth, ancestors) = root_ui.child_guard(&b);
        let child_ui = EmbedUi::with_guard(depth, ancestors);
        assert!(!child_ui.allows_preview(Some(&a)));
        assert!(!child_ui.allows_preview(Some(&b)));
    }

    #[test]
    fn progressive_append_loaded_blocks_preserves_user_edits_cursor_and_undo() {
        let b0 = Block::text("alpha");
        let b1 = Block::text("beta");
        let b0_id = b0.id;
        let mut core = Core::new(Document { title: RichText::plain("Long"), blocks: vec![b0, b1], ..Default::default() });
        core.markdown = true;
        core.sel = Selection::caret(Pos::new(b0_id, 5));
        core.insert_text("!");
        core.enter();
        core.insert_text("inserted line");
        let sel_after_edit = core.sel;
        assert_eq!(core.block(b0_id).unwrap().text.text, "alpha!");
        assert!(core.dirty);

        let prefix_len = core.doc.blocks.len();
        assert_eq!(prefix_len, 3);
        let tail0 = Block::text("gamma");
        let tail1 = Block::text("delta");
        let (t0_id, t1_id) = (tail0.id, tail1.id);
        core.append_loaded(vec![tail0, tail1]);
        let tight = tight_markdown_tail_blocks(&core.doc.blocks, prefix_len, &[0, 0]);

        assert_eq!(core.doc.blocks.len(), 5);
        assert_eq!(core.block(b0_id).unwrap().text.text, "alpha!");
        assert_eq!(core.sel, sel_after_edit);
        assert!(tight.contains(&t0_id) && tight.contains(&t1_id));

        let mut undos = 0;
        while core.undo() {
            undos += 1;
            assert!(core.block(t0_id).is_some() && core.block(t1_id).is_some());
        }
        assert!(undos >= 2);
        assert_eq!(core.block(b0_id).unwrap().text.text, "alpha");
        assert_eq!(core.doc.blocks.len(), 4);

        let mut redos = 0;
        while core.redo() {
            redos += 1;
            assert!(core.block(t0_id).is_some() && core.block(t1_id).is_some());
        }
        assert_eq!(redos, undos);
        assert_eq!(core.doc.blocks.len(), 5);
        assert_eq!(core.block(b0_id).unwrap().text.text, "alpha!");
    }

    #[test]
    fn doc_mention_conversion_preserves_nested_children_and_title() {
        let child = Block::text("Keep me");
        let child_id = child.id;
        let parent = Block::new(crate::model::BlockKind::Bullet, RichText::default()).with_children(vec![child]);
        let parent_id = parent.id;
        let mut core = Core::new(Document { title: RichText::plain("Header "), blocks: vec![parent], ..Default::default() });

        core.sel = Selection::caret(Pos::new(parent_id, 0));
        let link_pos = core
            .insert_doc_link(&InlineDocLink { id: "doc-sub".into(), title: "Sub".into() })
            .unwrap();
        let embed_id = inline_to_embed_in_core(&mut core, link_pos, EmbedBlock::new("Sub.md", EmbedView::Card)).unwrap();
        assert!(core.block(parent_id).is_some());
        assert_eq!(core.block(parent_id).unwrap().children.len(), 1);
        assert_eq!(core.block(parent_id).unwrap().children[0].id, child_id);
        assert!(core.block(embed_id).and_then(|b| b.as_embed()).is_some());
        assert!(core.undo());
        assert!(core.doc_link_at(link_pos).is_some());
        assert_eq!(core.block(parent_id).unwrap().children[0].id, child_id);

        let title_off = core.doc.title.text.len();
        core.doc.title.push(
            "\u{fffc}",
            crate::model::Marks {
                inline: Some(fdl_core::docxml::to_inline(crate::model::InlineKind::DocLink(
                    InlineDocLink { id: "doc-top".into(), title: "Top".into() },
                ))),
                ..Default::default()
            },
        );
        let title_link_pos = Pos::new(crate::editor::core::TITLE, title_off);
        let top_embed_id = inline_to_embed_in_core(&mut core, title_link_pos, EmbedBlock::new("Top.md", EmbedView::Card)).unwrap();
        assert_eq!(core.doc.blocks[0].id, top_embed_id);
        assert!(core.doc_link_at(title_link_pos).is_none());
        assert!(core.undo());
        assert!(core.doc_link_at(title_link_pos).is_some());
    }

    #[test]
    fn escape_with_pro_preserves_md_preview_across_extra_cursors_and_prioritizes_layers() {
        let doc = crate::docxml::parse("<title>T</title>\n<pre lang=\"markdown\"><code># Heading\n\nBody</code></pre>\n<p>next</p>\n").unwrap();
        let mut core = Core::new(doc);
        let md_id = core.doc.blocks[0].id;
        let next_id = core.doc.blocks[1].id;
        core.sel = Selection::caret(Pos::new(md_id, 0));
        core.extra_sels.push(Selection::caret(Pos::new(next_id, 0)));
        assert!(core.has_extra_cursors());

        let clean = EditorEscapeState::default();
        assert_eq!(
            resolve_editor_escape_with_pro(EditorEscapeState { lightbox: true, ..clean }, true, true, true),
            EditorEscapeStep::Base(EditorEscapeAction::CloseLightbox)
        );
        assert_eq!(
            resolve_editor_escape_with_pro(clean, true, true, true),
            EditorEscapeStep::CloseAiRewrite
        );
        assert_eq!(
            resolve_editor_escape_with_pro(EditorEscapeState { mention: true, ..clean }, false, true, true),
            EditorEscapeStep::Base(EditorEscapeAction::CloseMention)
        );
        assert_eq!(
            resolve_editor_escape_with_pro(clean, false, true, true),
            EditorEscapeStep::CancelFormatPainter
        );

        let held = Some(md_id);
        let step = resolve_editor_escape_with_pro(
            EditorEscapeState {
                md_code_previewable: md_preview_escape_target_in(&core, false, held).is_some(),
                ..clean
            },
            false,
            false,
            core.has_extra_cursors(),
        );
        assert_eq!(step, EditorEscapeStep::ClearExtraCursors);
        assert!(core.clear_extra_cursors());
        assert!(!core.has_extra_cursors());
        assert_eq!(escape_step_scroll_intent(step, true, held.is_some()), ScrollIntent::PreserveViewport);
        assert_eq!(escape_step_scroll_intent(step, false, false), ScrollIntent::RevealCaret);
        assert_eq!(escape_step_scroll_intent(step, true, false), ScrollIntent::RevealCaret);
        assert_eq!(
            escape_step_scroll_intent(EditorEscapeStep::CancelFormatPainter, false, false),
            ScrollIntent::PreserveViewport
        );
    }

    #[test]
    fn multiline_code_click_selects_clicked_line_not_entire_block() {
        use super::{click_selection_range, hard_line_range};
        let code = "cargo test --workspace\ncargo clippy --all-targets\npython3 scripts/lint.py";
        let line2_start = code.find("cargo clippy").unwrap();
        let line2_end = line2_start + "cargo clippy --all-targets".len();
        let inside_line2 = line2_start + 8;

        assert_eq!(click_selection_range(code, inside_line2, 1, true), None);
        assert_eq!(click_selection_range(code, inside_line2, 2, true), Some(line2_start..line2_end));
        assert_eq!(click_selection_range(code, line2_end, 2, true), Some(line2_start..line2_end));
        assert_eq!(click_selection_range(code, inside_line2, 3, true), Some(line2_start..line2_end));
        assert_eq!(click_selection_range(code, inside_line2, 4, true), Some(0..code.len()));

        let single_code = "cargo test --workspace";
        assert_eq!(click_selection_range(single_code, 7, 2, true), Some(6..10));
        assert_eq!(click_selection_range(single_code, single_code.len(), 2, true), Some(0..single_code.len()));
        assert_eq!(click_selection_range(single_code, 7, 3, true), Some(0..single_code.len()));

        let para = "first line\nsecond line";
        assert_eq!(click_selection_range(para, 13, 2, false), Some(11..17));
        assert_eq!(click_selection_range(para, para.len(), 2, false), Some(para.len()..para.len()));
        assert_eq!(click_selection_range(para, 13, 3, false), Some(11..para.len()));
        assert_eq!(click_selection_range(para, 13, 4, false), Some(0..para.len()));

        let single_para = "hello world";
        assert_eq!(click_selection_range(single_para, single_para.len(), 2, false), Some(single_para.len()..single_para.len()));

        let cjk_code = "echo 你好世界\necho 再见";
        let line1_end = "echo 你好世界".len();
        assert_eq!(click_selection_range(cjk_code, 6, 2, true), Some(0..line1_end));
        assert_eq!(hard_line_range(cjk_code, 0), Some(0..line1_end));
        assert_eq!(hard_line_range(cjk_code, 1), Some(line1_end + 1..cjk_code.len()));
        assert_eq!(hard_line_range(cjk_code, 2), None);
    }
}
