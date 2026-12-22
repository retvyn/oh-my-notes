use super::action::BoardAction;
use super::binding::{
    BindOpts, BindingCtx, PointUpdate, PointsPositionUpdates, UpdateBoundOpts,
    bind_or_unbind_binding_element, update_bound_elements,
};
use super::bounds::get_element_absolute_coords;
use super::canvas::{Gesture, Mods};
use super::chrome::tip::ExTip;
use super::consts::DRAGGING_THRESHOLD;
use super::flowchart::LinkDirection;
use super::history::CaptureUpdateAction;
use super::linear::{LinearElementEditor, SuggestedBinding};
use super::new_element::new_arrow_element;
use fdl_core::board::note_card::{
    CardControl, CardLayoutMode, CardPort, DEFAULT_NOTE_CARD_HEIGHT, DEFAULT_NOTE_CARD_WIDTH,
    NOTE_CARD_DEFAULT_GAP, NOTE_CARD_PALETTE, auto_layout_note_cards, build_extracted_note_payload,
    card_control_at, card_port_anchor, card_port_at, create_linked_child_card, create_note_card,
    default_card_tint, extract_to_note_card, is_note_card, note_card_data, note_card_excerpt,
    resolve_card_colors, set_note_card_color, toggle_note_card_collapsed, update_note_card_doc_ref,
    update_note_card_preview,
};
use super::types::{BindMode, Element, ElementType, Roundness, roundness};
use super::viewport::{Fit, FitOpts, zoom_to_fit_bounds};
use super::{BoardEvent, BoardView, FIT_OFFSETS, Hooks};
use crate::design::{
    self, Button, ButtonSize, Dialog, Field, KbdGroup, MenuItem, Pointer as _, ToastTone,
};
use crate::editor::core::{Core, Pos, Selection, TITLE};
use crate::editor::view::{Editor, EditorEvent};
use crate::input::{TextField, TextFieldEvent};
use crate::shared_store::SharedStore;
use fdl_core::app_url::Target;
use fdl_core::model::{Document, InlineDocLink, RichText};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

const DRAWER_DEFAULT_W: f32 = 460.;
const DRAWER_MIN_W: f32 = 340.;

pub(crate) fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryNoteItem {
    pub id: String,
    pub rel_path: String,
    pub title: String,
    pub excerpt: String,
    pub markdown: bool,
    pub modified: u64,
}

pub struct NoteCardPicker {
    pub at: [f64; 2],
    pub field: Entity<TextField>,
    pub notes: Vec<LibraryNoteItem>,
    pub selected: usize,
    pub scroll: ScrollHandle,
    pub grab: bool,
    _sub: Subscription,
}

pub struct OpenCardDrawer {
    pub card_id: String,
    pub doc_id: String,
    pub rel_path: String,
    pub persisted: bool,
    pub target_read_only: bool,
    pub editor: Entity<Editor>,
    pub dirty: bool,
    pub save: Option<Task<()>>,
    _sub: Subscription,
}

#[derive(Clone, Debug)]
pub struct PortPress {
    pub card_id: String,
    pub port: CardPort,
    pub origin_screen: Point<Pixels>,
}

#[derive(Default)]
pub struct NoteCardsUi {
    pub picker: Option<NoteCardPicker>,
    pub picker_focus: Option<design::DialogFocus>,
    pub drawer: Option<OpenCardDrawer>,
    pub drawer_width: Option<f32>,
    pub drawer_grip: Option<(f32, f32)>,
    pub hovered_card: Option<String>,
    pub hovered_port: Option<(String, CardPort)>,
    pub hovered_control: Option<(String, CardControl)>,
    pub pressed_control: Option<(String, CardControl, Point<Pixels>)>,
    pub port_press: Option<PortPress>,
}

fn shared_store(cx: &App) -> Option<SharedStore> {
    cx.try_global::<SharedStore>().cloned()
}

fn slashed(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn note_card_doc_url(doc_id: &str) -> String {
    Target::Doc {
        top: None,
        doc: doc_id.to_string(),
        block: None,
        comment: None,
        element: None,
    }
    .to_url()
}

pub fn list_library_notes(cx: &App) -> Vec<LibraryNoteItem> {
    let Some(store) = shared_store(cx) else {
        return vec![];
    };
    let mut out = vec![];
    store.listed(|tops| {
        for e in tops.iter().flat_map(|r| &r.1) {
            if e.meta.folder.is_some()
                || e.meta.local()
                || e.meta.kind != crate::store::DocKind::Doc
            {
                continue;
            }
            let title = if e.title.trim().is_empty() {
                crate::settings::display_title(&e.title)
            } else {
                e.title.clone()
            };
            out.push(LibraryNoteItem {
                id: e.id.clone(),
                rel_path: e.meta.rel.clone(),
                title,
                excerpt: note_card_excerpt(&e.body, 220),
                markdown: e.meta.markdown,
                modified: e.meta.modified,
            });
        }
    });
    for item in &mut out {
        if store.is_encrypted(&item.id) {
            item.excerpt.clear();
        }
    }
    out.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.title.cmp(&b.title))
    });
    out
}

pub fn filter_library_notes(notes: &[LibraryNoteItem], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..notes.len()).take(200).collect();
    }
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.title.to_lowercase().contains(&q)
                || n.rel_path.to_lowercase().contains(&q)
                || n.excerpt.to_lowercase().contains(&q)
                || fdl_core::spell::matches(&n.title, &q)
        })
        .map(|(i, _)| i)
        .take(200)
        .collect()
}

fn note_parent_folder(doc_id: &str, cx: &App) -> Option<String> {
    let store = shared_store(cx)?;
    store.listed(|tops| {
        tops.iter()
            .flat_map(|r| &r.1)
            .find(|e| e.id == doc_id)
            .and_then(|e| e.meta.parent.clone())
    })
}

fn rel_path_in_store(store: &SharedStore, id: &str) -> String {
    store
        .listed(|tops| {
            tops.iter()
                .flat_map(|r| &r.1)
                .find(|e| e.id == id)
                .map(|e| e.meta.rel.clone())
        })
        .filter(|r| !r.is_empty())
        .or_else(|| {
            let path = store.file_path(id)?;
            let key = store.folder_of_path(&path)?;
            let top = store.top_path(&key)?;
            path.strip_prefix(&top).ok().map(slashed)
        })
        .unwrap_or_default()
}

fn create_note_in_store(
    store: &mut SharedStore,
    title: &str,
    body_markdown: &str,
    prefer_markdown: bool,
    parent_hint: Option<&str>,
) -> Option<(String, String, String, String)> {
    let trimmed = title.trim();
    let final_title = if trimmed.is_empty() {
        pick("Untitled Note", "未命名笔记").to_string()
    } else {
        trimmed.to_string()
    };
    let mut doc = if body_markdown.trim().is_empty() {
        let mut d = Document::default();
        d.title = RichText::plain(final_title.clone());
        d
    } else {
        let mut d = fdl_core::markdown::parse_file(body_markdown, &final_title, None);
        d.title = RichText::plain(final_title.clone());
        d
    };
    let excerpt = note_card_excerpt(&doc.plain_text(), 220);
    let created = if prefer_markdown {
        store.create_markdown_in(&doc, "", parent_hint)
    } else {
        store.create_from_in(&doc, parent_hint)
    };
    let id = created.ok()?;
    let _ = store.list();
    let rel = rel_path_in_store(store, &id);
    if doc.title.text.trim().is_empty() {
        doc.title = RichText::plain(final_title.clone());
    }
    Some((id, rel, final_title, excerpt))
}

fn notify_workspaces_library_changed(cx: &mut Context<BoardView>) {
    let windows: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(|h| h.downcast::<crate::app::Workspace>())
        .collect();
    if windows.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        for h in windows {
            let _ = h.update(cx, |ws, _, cx| {
                ws.entries.set(ws.store.listed_rows());
                ws.sort();
                cx.notify();
            });
        }
    });
}

fn create_store_note(
    title: &str,
    body_markdown: &str,
    prefer_markdown: bool,
    parent_hint: Option<&str>,
    cx: &mut Context<BoardView>,
) -> Option<(String, String, String, String)> {
    let mut store = shared_store(cx)?;
    let created = create_note_in_store(&mut store, title, body_markdown, prefer_markdown, parent_hint)?;
    notify_workspaces_library_changed(cx);
    Some(created)
}

struct LoadedStoreNote {
    doc_id: String,
    rel_path: String,
    doc: Document,
    meta: Option<crate::store::Meta>,
    doc_dir: Option<std::path::PathBuf>,
}

fn resolve_store_note_id(store: &SharedStore, doc_id: &str, rel_path: &str) -> Option<(String, String)> {
    let listed = store.listed(|tops| {
        let mut by_rel: Option<(String, String)> = None;
        for e in tops.iter().flat_map(|r| &r.1) {
            if e.meta.folder.is_some()
                || e.meta.local()
                || e.meta.kind != crate::store::DocKind::Doc
            {
                continue;
            }
            if !doc_id.is_empty() && e.id == doc_id {
                return Some((e.id.clone(), e.meta.rel.clone()));
            }
            if by_rel.is_none() && !rel_path.is_empty() && e.meta.rel == rel_path {
                by_rel = Some((e.id.clone(), e.meta.rel.clone()));
            }
        }
        by_rel
    });
    if listed.is_some() {
        return listed;
    }
    if !doc_id.is_empty() && store.file_path(doc_id).is_some() {
        return Some((doc_id.to_string(), rel_path_in_store(store, doc_id)));
    }
    None
}

enum NoteLookup {
    Loaded(LoadedStoreNote),
    LockedEncrypted,
    Missing,
}

#[cfg(test)]
impl NoteLookup {
    fn expect(self, msg: &str) -> LoadedStoreNote {
        match self {
            Self::Loaded(l) => l,
            _ => panic!("{msg}"),
        }
    }
}

fn load_note_from_store(
    store: &SharedStore,
    doc_id: &str,
    rel_path: &str,
    has_peer: bool,
) -> NoteLookup {
    let Some((id, rel)) = resolve_store_note_id(store, doc_id, rel_path) else {
        return NoteLookup::Missing;
    };
    if store.is_encrypted(&id) && !store.is_unlocked(&id) {
        return NoteLookup::LockedEncrypted;
    }
    let doc = match store.load_for_edit(&id, has_peer) {
        Ok(d) => d,
        Err(e) => {
            log::error!("note card load failed {id}: {e:#}");
            if e.downcast_ref::<fdl_core::doc_crypto::CryptoError>().is_some() {
                return NoteLookup::LockedEncrypted;
            }
            return NoteLookup::Missing;
        }
    };
    let meta = store.listed(|tops| {
        tops.iter()
            .flat_map(|r| &r.1)
            .find(|e| e.id == id)
            .map(|e| e.meta.clone())
    });
    let doc_dir = store
        .file_path(&id)
        .and_then(|p| p.parent().map(Path::to_path_buf));
    NoteLookup::Loaded(LoadedStoreNote {
        doc_id: id,
        rel_path: if rel.is_empty() { rel_path.to_string() } else { rel },
        doc,
        meta,
        doc_dir,
    })
}

pub fn is_drawer_focused(me: &BoardView, window: &Window, cx: &App) -> bool {
    me.note_cards
        .drawer
        .as_ref()
        .is_some_and(|d| d.editor.read(cx).focus.contains_focused(window, cx))
}

pub fn is_modal_open(me: &BoardView) -> bool {
    me.note_cards.picker.is_some()
}

pub fn canvas_center(me: &BoardView) -> [f64; 2] {
    let c = me.canvas();
    me.scene_point(point(
        px((c.offset_left + c.width / 2.) as f32),
        px((c.offset_top + c.height / 2.) as f32),
    ))
}

pub fn open_picker(
    me: &mut BoardView,
    at: Option<[f64; 2]>,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    if me.app.view_mode_enabled {
        return;
    }
    me.finish_pending(window, cx);
    me.menu = None;
    me.help = false;
    super::chrome::set_pop(None, cx);
    let pos = at.unwrap_or_else(|| canvas_center(me));
    let notes = list_library_notes(cx);
    let field = cx.new(|cx| {
        let mut t = TextField::new(
            pick(
                "Search notes or type a title to create...",
                "搜索笔记或输入标题新建卡片...",
            ),
            cx,
        );
        t.size = 14.;
        t.line_height = 16.;
        t.placeholder_color = design::color::placeholder();
        t
    });
    let sub = cx.subscribe_in(
        &field,
        window,
        |me: &mut BoardView, _, ev: &TextFieldEvent, window, cx| {
            let Some(p) = &mut me.note_cards.picker else {
                return;
            };
            match ev {
                TextFieldEvent::Changed => {
                    p.selected = 0;
                    cx.notify();
                }
                TextFieldEvent::Up | TextFieldEvent::Down => {
                    let q = p.field.read(cx).text.clone();
                    let count = filter_library_notes(&p.notes, &q).len() + 1;
                    if count > 0 {
                        if *ev == TextFieldEvent::Down {
                            p.selected = (p.selected + 1) % count;
                        } else if p.selected == 0 {
                            p.selected = count - 1;
                        } else {
                            p.selected -= 1;
                        }
                        p.scroll.scroll_to_item(p.selected);
                    }
                    cx.notify();
                }
                TextFieldEvent::Submit => {
                    confirm_picker_selection(me, window, cx);
                }
                TextFieldEvent::Cancel => {
                    close_picker(me, cx);
                }
                _ => {}
            }
        },
    );
    me.note_cards.picker = Some(NoteCardPicker {
        at: pos,
        field,
        notes,
        selected: 0,
        scroll: ScrollHandle::new(),
        grab: true,
        _sub: sub,
    });
    cx.notify();
}

pub fn close_picker(me: &mut BoardView, cx: &mut Context<BoardView>) {
    if me.note_cards.picker.take().is_some() {
        me.refocus = true;
        cx.notify();
    }
}

pub(crate) fn grab_picker(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) {
    let Some(p) = &mut me.note_cards.picker else {
        return;
    };
    if !std::mem::take(&mut p.grab) {
        return;
    }
    let fh = p.field.read(cx).focus_handle(cx);
    window.focus(&fh, cx);
}

fn confirm_picker_selection(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) {
    let Some(p) = me.note_cards.picker.as_ref() else {
        return;
    };
    let q = p.field.read(cx).text.clone();
    let matches = filter_library_notes(&p.notes, &q);
    let sel = p.selected;
    let at = p.at;
    if sel == 0 {
        close_picker(me, cx);
        create_blank_note_card(me, at, q.trim(), window, cx);
        return;
    }
    if let Some(&idx) = matches.get(sel - 1)
        && let Some(item) = p.notes.get(idx).cloned()
    {
        close_picker(me, cx);
        insert_note_card(me, &item, at, window, cx);
    }
}

pub fn insert_note_card(
    me: &mut BoardView,
    item: &LibraryNoteItem,
    at: [f64; 2],
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    let pos = [
        at[0] - DEFAULT_NOTE_CARD_WIDTH / 2.,
        at[1] - DEFAULT_NOTE_CARD_HEIGHT / 2.,
    ];
    let mut card = create_note_card(
        &item.id,
        &item.rel_path,
        &item.title,
        &item.excerpt,
        pos,
        [DEFAULT_NOTE_CARD_WIDTH, DEFAULT_NOTE_CARD_HEIGHT],
        default_card_tint().bg,
    );
    if let Some(fid) = me.top_frame_at(at, &BTreeSet::new()) {
        card.frame_id = Some(fid);
    }
    let cid = card.id.clone();
    me.scene.insert_element(card);
    super::tools::selection::select_only(me, std::slice::from_ref(&cid), false);
    me.commit(Some(CaptureUpdateAction::Immediately), cx);
    me.focus(window, cx);
}

pub fn create_blank_note_card(
    me: &mut BoardView,
    at: [f64; 2],
    title: &str,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    let default_title = if title.trim().is_empty() {
        pick("Untitled Note", "未命名笔记").to_string()
    } else {
        title.trim().to_string()
    };
    let Some((doc_id, rel_path, final_title, excerpt)) =
        create_store_note(&default_title, "", false, None, cx)
    else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Error,
            pick("Could not create note file in library", "无法在文档库中创建笔记文件").to_string(),
        ));
        return;
    };
    let item = LibraryNoteItem {
        id: doc_id,
        rel_path,
        title: final_title,
        excerpt,
        markdown: false,
        modified: crate::time::now(),
    };
    insert_note_card(me, &item, at, window, cx);
    if let Some(cid) = me.app.selected_element_ids.iter().next().cloned() {
        open_drawer(me, &cid, window, cx);
    }
}

pub fn create_linked_child_note(
    me: &mut BoardView,
    parent_id: &str,
    direction: LinkDirection,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    if me.app.view_mode_enabled {
        return;
    }
    let Some(parent_data) = me
        .scene
        .get_non_deleted_element(parent_id)
        .and_then(note_card_data)
    else {
        return;
    };
    let parent_folder = note_parent_folder(&parent_data.doc_id, cx);
    let title = pick("Untitled Note", "未命名笔记");
    let Some((doc_id, rel_path, final_title, excerpt)) =
        create_store_note(title, "", false, parent_folder.as_deref(), cx)
    else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Error,
            pick("Could not create note file in library", "无法在文档库中创建笔记文件").to_string(),
        ));
        return;
    };
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let Some((child, _arrow)) = create_linked_child_card(
        &mut me.scene,
        parent_id,
        &doc_id,
        &rel_path,
        &final_title,
        &excerpt,
        direction,
        None,
        me.app.zoom,
        &hooks,
    ) else {
        return;
    };
    let cid = child.id.clone();
    super::tools::selection::select_only(me, std::slice::from_ref(&cid), false);
    me.commit(Some(CaptureUpdateAction::Immediately), cx);
    ensure_element_visible(me, &cid, cx);
    open_drawer(me, &cid, window, cx);
}

fn ensure_element_visible(me: &mut BoardView, id: &str, cx: &mut Context<BoardView>) {
    let Some(e) = me.scene.get_non_deleted_element(id) else {
        return;
    };
    let [x1, y1, x2, y2, ..] = get_element_absolute_coords(e, &me.scene, false);
    let vp = me.viewport();
    let c = me.canvas();
    let drawer_w = if me.note_cards.drawer.is_some() {
        drawer_width(me) as f64
    } else {
        0.
    };
    let left = (FIT_OFFSETS.left) / vp.zoom - vp.scroll_x;
    let top = (FIT_OFFSETS.top) / vp.zoom - vp.scroll_y;
    let right = (c.width - FIT_OFFSETS.right - drawer_w) / vp.zoom - vp.scroll_x;
    let bottom = (c.height - FIT_OFFSETS.bottom) / vp.zoom - vp.scroll_y;
    if x1 >= left && y1 >= top && x2 <= right && y2 <= bottom {
        return;
    }
    let mut offsets = FIT_OFFSETS;
    offsets.right += drawer_w;
    let next = zoom_to_fit_bounds(
        [x1 - 40., y1 - 40., x2 + 40., y2 + 40.],
        vp,
        c,
        FitOpts {
            fit: Fit::ScaleDown,
            offsets: Some(offsets),
            ..Default::default()
        },
    );
    me.set_viewport(next, cx);
}

pub fn toggle_collapse(me: &mut BoardView, card_id: &str, cx: &mut Context<BoardView>) {
    if me.app.view_mode_enabled {
        return;
    }
    let changed = me
        .scene
        .mutate_element(card_id, true, |e| {
            toggle_note_card_collapsed(e);
        });
    if !changed {
        return;
    }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    update_bound_elements(card_id, &mut me.scene, &UpdateBoundOpts::default(), &hooks);
    me.commit(Some(CaptureUpdateAction::Immediately), cx);
}

pub fn set_card_color(me: &mut BoardView, card_id: &str, color: &str, cx: &mut Context<BoardView>) {
    if me.app.view_mode_enabled {
        return;
    }
    let changed = me.scene.mutate_element(card_id, true, |e| {
        set_note_card_color(e, color);
    });
    if changed {
        me.commit(Some(CaptureUpdateAction::Immediately), cx);
    }
}

pub fn auto_layout(me: &mut BoardView, mode: CardLayoutMode, cx: &mut Context<BoardView>) {
    if me.app.view_mode_enabled {
        return;
    }
    let sel_ids: Vec<String> = me
        .selected_elements()
        .into_iter()
        .map(|e| e.id.clone())
        .collect();
    let targets = if sel_ids.len() >= 2 {
        sel_ids
    } else {
        me.scene
            .non_deleted_elements()
            .filter(|e| is_note_card(e))
            .map(|e| e.id.clone())
            .collect()
    };
    if targets.len() < 2 {
        return;
    }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let moved = auto_layout_note_cards(&mut me.scene, &targets, mode, NOTE_CARD_DEFAULT_GAP, &hooks);
    if !moved.is_empty() {
        me.commit(Some(CaptureUpdateAction::Immediately), cx);
    }
}

pub fn open_note_in_tab(me: &mut BoardView, card_id: &str, cx: &mut Context<BoardView>) {
    save_drawer(me, cx);
    let Some(data) = me
        .scene
        .get_non_deleted_element(card_id)
        .and_then(note_card_data)
    else {
        return;
    };
    let Some((resolved_id, _)) = shared_store(cx)
        .and_then(|s| resolve_store_note_id(&s, &data.doc_id, &data.rel_path))
    else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Info,
            pick("No linked note file found", "未找到关联的笔记文件").to_string(),
        ));
        return;
    };
    cx.emit(BoardEvent::OpenLink(note_card_doc_url(&resolved_id)));
}

pub fn refresh_card_previews(me: &mut BoardView, cx: &mut Context<BoardView>) {
    let notes = list_library_notes(cx);
    if notes.is_empty() {
        return;
    }
    let card_ids: Vec<String> = me
        .scene
        .non_deleted_elements()
        .filter(|e| is_note_card(e))
        .map(|e| e.id.clone())
        .collect();
    let mut any = false;
    for cid in card_ids {
        let Some(data) = me
            .scene
            .get_non_deleted_element(&cid)
            .and_then(note_card_data)
        else {
            continue;
        };
        let found = notes
            .iter()
            .find(|n| !data.doc_id.is_empty() && n.id == data.doc_id)
            .or_else(|| {
                notes
                    .iter()
                    .find(|n| !data.rel_path.is_empty() && n.rel_path == data.rel_path)
            });
        if let Some(n) = found {
            any |= me.scene.mutate_element(&cid, true, |e| {
                update_note_card_doc_ref(e, &n.id, &n.rel_path, &n.title, &n.excerpt);
            });
        }
    }
    if any {
        me.commit(Some(CaptureUpdateAction::Never), cx);
    }
}

pub fn open_drawer(
    me: &mut BoardView,
    card_id: &str,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    if me
        .note_cards
        .drawer
        .as_ref()
        .is_some_and(|d| d.card_id == card_id)
    {
        if let Some(d) = &me.note_cards.drawer {
            let fh = d.editor.read(cx).focus.clone();
            window.focus(&fh, cx);
        }
        return;
    }
    close_drawer(me, cx);
    if me.library.is_some() {
        super::library::close(me, cx);
    }
    if me.search.is_some() {
        super::find::close(me, cx);
    }
    me.menu = None;
    super::chrome::set_pop(None, cx);

    let Some(data) = me
        .scene
        .get_non_deleted_element(card_id)
        .and_then(note_card_data)
    else {
        return;
    };

    let Some(store) = shared_store(cx) else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Info,
            pick("No linked note file found", "未找到关联的笔记文件").to_string(),
        ));
        return;
    };
    let target_id = resolve_store_note_id(&store, &data.doc_id, &data.rel_path).map(|(id, _)| id);
    let peer = target_id.as_deref().and_then(|id| {
        crate::app::Workspace::open_editor_for(id, cx)
    });
    let loaded = match load_note_from_store(&store, &data.doc_id, &data.rel_path, peer.is_some()) {
        NoteLookup::Loaded(l) => l,
        NoteLookup::LockedEncrypted => {
            cx.emit(BoardEvent::Toast(
                ToastTone::Info,
                crate::crypto_ui::crypto_error_message(&fdl_core::doc_crypto::CryptoError::Locked(data.doc_id.clone())),
            ));
            return;
        }
        NoteLookup::Missing => {
            cx.emit(BoardEvent::Toast(
                ToastTone::Info,
                pick("No linked note file found", "未找到关联的笔记文件").to_string(),
            ));
            return;
        }
    };
    let doc_id = loaded.doc_id;
    let rel_path = loaded.rel_path;
    let doc = loaded.doc;
    let meta = loaded.meta;
    let doc_dir = loaded.doc_dir;
    let persisted = true;
    let target_locked = store.is_locked(&doc_id);
    let target_read_only = target_locked || meta.as_ref().is_some_and(|m| m.read_only_file() || m.reading);

    let read_only = me.app.view_mode_enabled || target_read_only;
    let editor = cx.new(|cx| {
        let mut e = Editor::new(
            doc,
            meta.as_ref().map_or_else(crate::time::now, |m| m.modified),
            None,
            window,
            cx,
        );
        if let Some(m) = &meta {
            e.created = m.created;
            e.markdown = m.markdown;
            e.core.markdown = m.markdown;
        }
        e.doc_id = doc_id.clone();
        e.doc_dir = doc_dir;
        e.cat_pinned = false;
        e.locked = target_locked;
        e.read_only = read_only;
        e
    });
    if let Some(p) = peer {
        let core = p.read(cx).core.clone();
        editor.update(cx, |e, cx| e.receive_document(&core, cx));
    }
    let sub = cx.subscribe_in(
        &editor,
        window,
        |me, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Changed => drawer_changed(me, cx),
            EditorEvent::Save => { save_drawer(me, cx); }
            EditorEvent::LockedEdit => {
                cx.emit(BoardEvent::Toast(
                    ToastTone::Info,
                    pick("Document is locked — unlock it before editing", "文档已锁定，请先解锁再编辑").to_string(),
                ));
            }
            EditorEvent::OpenDoc(target_id) | EditorEvent::OpenDocAt(target_id, _) => {
                save_drawer(me, cx);
                let on_board = me
                    .scene
                    .non_deleted_elements()
                    .find(|e| note_card_data(e).is_some_and(|d| d.doc_id == *target_id))
                    .map(|e| e.id.clone());
                if let Some(cid) = on_board {
                    super::tools::selection::select_only(me, std::slice::from_ref(&cid), false);
                    ensure_element_visible(me, &cid, cx);
                    open_drawer(me, &cid, window, cx);
                } else {
                    cx.emit(BoardEvent::OpenLink(note_card_doc_url(target_id)));
                }
            }
            EditorEvent::Dismiss => {
                close_drawer(me, cx);
                me.focus(window, cx);
            }
            _ => {}
        },
    );
    let fh = editor.read(cx).focus.clone();
    me.note_cards.drawer = Some(OpenCardDrawer {
        card_id: card_id.to_string(),
        doc_id,
        rel_path,
        persisted,
        target_read_only,
        editor,
        dirty: false,
        save: None,
        _sub: sub,
    });
    window.focus(&fh, cx);
    cx.notify();
}

fn sync_cards_for_doc(
    scene: &mut super::scene::Scene,
    doc_id: &str,
    card_id: &str,
    rel_path: &str,
    title: &str,
    excerpt: &str,
) -> bool {
    let ids: Vec<String> = scene
        .non_deleted_elements()
        .filter(|e| {
            is_note_card(e)
                && (e.id == card_id
                    || (!doc_id.is_empty()
                        && note_card_data(e).is_some_and(|d| d.doc_id == doc_id)))
        })
        .map(|e| e.id.clone())
        .collect();
    let mut changed = false;
    for id in ids {
        changed |= scene.mutate_element(&id, true, |e| {
            if !rel_path.is_empty() {
                update_note_card_doc_ref(e, doc_id, rel_path, title, excerpt);
            } else {
                update_note_card_preview(e, title, excerpt);
            }
        });
    }
    changed
}

fn drawer_changed(me: &mut BoardView, cx: &mut Context<BoardView>) {
    let Some(d) = me.note_cards.drawer.as_mut() else {
        return;
    };
    d.dirty = true;
    let (card_id, doc_id, rel_path, persisted, editor) = (
        d.card_id.clone(),
        d.doc_id.clone(),
        d.rel_path.clone(),
        d.persisted,
        d.editor.clone(),
    );
    let (title, excerpt, core_clone) = {
        let ed = editor.read(cx);
        let doc = ed.core.committed_doc();
        (
            doc.title.text.clone(),
            note_card_excerpt(&doc.plain_text(), 220),
            ed.core.clone(),
        )
    };
    let encrypted = persisted && shared_store(cx).is_some_and(|s| s.is_encrypted(&doc_id) || s.enclosing_vault(&doc_id).is_some());
    let card_excerpt = if encrypted { String::new() } else { excerpt };
    if persisted {
        crate::app::Workspace::mirror_note(&doc_id, &core_clone, cx);
    }
    if sync_cards_for_doc(&mut me.scene, &doc_id, &card_id, &rel_path, &title, &card_excerpt) {
        me.commit(Some(CaptureUpdateAction::Never), cx);
    }
    if let Some(d) = me.note_cards.drawer.as_mut() {
        d.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |me, cx| { save_drawer(me, cx); });
        }));
    }
    cx.notify();
}

fn doc_preview_snapshot(doc: &Document) -> (String, String, String, Option<String>) {
    let title = doc.title.text.clone();
    let plain = doc.plain_text();
    let excerpt = note_card_excerpt(&plain, 220);
    (title, plain, excerpt, doc.icon.clone())
}

pub fn save_drawer(me: &mut BoardView, cx: &mut Context<BoardView>) -> bool {
    let Some(d) = me.note_cards.drawer.as_mut().filter(|d| d.dirty) else {
        return true;
    };
    d.save = None;
    let (card_id, doc_id, persisted, editor) = (
        d.card_id.clone(),
        d.doc_id.clone(),
        d.persisted,
        d.editor.clone(),
    );
    let doc = editor.read(cx).core.committed_doc().into_owned();
    let (mut title, mut plain, mut excerpt, mut icon) = doc_preview_snapshot(&doc);
    let mut next_rel = d.rel_path.clone();
    let mut encrypted = false;
    let mut ok = true;

    if persisted && let Some(store) = shared_store(cx) {
        encrypted = store.is_encrypted(&doc_id) || store.enclosing_vault(&doc_id).is_some();
        match store.with(Some(&doc_id), |s| s.save_editor(&doc_id, &doc)) {
            Ok(meta) => {
                if let Some(d) = me.note_cards.drawer.as_mut() {
                    d.dirty = false;
                    d.rel_path = meta.rel.clone();
                }
                next_rel = meta.rel.clone();
                if let Ok(Some(m)) =
                    store.with(Some(&doc_id), |s| Ok(s.take_outside_merge(&doc_id)))
                {
                    (title, plain, excerpt, icon) = doc_preview_snapshot(&m.doc);
                    let merged_core = editor.update(cx, |e, cx| {
                        e.receive_external(&m.doc, cx);
                        e.core.clone()
                    });
                    crate::app::Workspace::mirror_note(&doc_id, &merged_core, cx);
                }
                editor.update(cx, |e, _| e.modified = meta.modified);
                store.update_listed(&doc_id, |e| {
                    e.title = title.clone();
                    e.icon = icon.clone();
                    if !encrypted {
                        e.body = plain.clone().into();
                    }
                    e.meta.rel = meta.rel.clone();
                    e.meta.modified = meta.modified;
                });
                if let Some(p) = store.file_path(&doc_id) {
                    crate::cloud::Cloud::saved(&p, cx);
                }
                crate::app::Workspace::mark_note_saved(&doc_id, meta.modified, cx);
                notify_workspaces_library_changed(cx);
            }
            Err(e) => {
                ok = false;
                log::error!("note card save failed {doc_id}: {e:#}");
                cx.emit(BoardEvent::Toast(
                    ToastTone::Error,
                    crate::settings::text("保存失败").to_string(),
                ));
            }
        }
    } else if let Some(d) = me.note_cards.drawer.as_mut() {
        d.dirty = false;
    }

    let card_excerpt = if encrypted { String::new() } else { excerpt };
    if sync_cards_for_doc(&mut me.scene, &doc_id, &card_id, &next_rel, &title, &card_excerpt) {
        me.commit(Some(CaptureUpdateAction::Never), cx);
    }
    cx.notify();
    ok
}

pub fn sync_drawer_lock(me: &mut BoardView, cx: &mut Context<BoardView>) {
    let Some(store) = shared_store(cx) else { return };
    let Some(d) = me.note_cards.drawer.as_mut().filter(|d| d.persisted) else { return };
    let target_locked = store.is_locked(&d.doc_id);
    let meta_ro = store.listed(|tops| {
        tops.iter()
            .flat_map(|r| &r.1)
            .find(|e| e.id == d.doc_id)
            .is_some_and(|e| e.meta.read_only_file() || e.meta.reading)
    });
    d.target_read_only = target_locked || meta_ro;
    let ro = me.app.view_mode_enabled || d.target_read_only;
    let ed = d.editor.clone();
    ed.update(cx, |e, cx| {
        e.locked = target_locked;
        if e.read_only != ro {
            e.set_read_only(ro, cx);
        }
    });
    cx.notify();
}

pub fn close_locked_encrypted_drawer(me: &mut BoardView, cx: &mut Context<BoardView>) {
    let Some(store) = shared_store(cx) else { return };
    let should_close = me
        .note_cards
        .drawer
        .as_ref()
        .is_some_and(|d| d.persisted && store.is_encrypted(&d.doc_id) && !store.is_unlocked(&d.doc_id));
    if !should_close {
        return;
    }
    if let Some(d) = me.note_cards.drawer.take() {
        store.forget_loaded(&d.doc_id);
        me.note_cards.drawer_grip = None;
        me.refocus = true;
        cx.notify();
    }
}

pub fn close_drawer(me: &mut BoardView, cx: &mut Context<BoardView>) {
    save_drawer(me, cx);
    if let Some(d) = me.note_cards.drawer.take() {
        if d.persisted {
            let doc_id = d.doc_id.clone();
            cx.defer(move |cx| {
                if crate::app::Workspace::showing(&doc_id, cx).is_empty()
                    && let Some(store) = shared_store(cx)
                {
                    store.forget_loaded(&doc_id);
                }
            });
        }
        me.note_cards.drawer_grip = None;
        me.refocus = true;
        cx.notify();
    }
}

pub(crate) fn follow_scene(me: &mut BoardView, cx: &mut Context<BoardView>) {
    if let Some(card_id) = me.note_cards.drawer.as_ref().map(|d| d.card_id.clone())
        && me.scene.get_non_deleted_element(&card_id).is_none()
    {
        close_drawer(me, cx);
    }
}

pub fn extract_text_from_core(core: &mut Core) -> Option<String> {
    let sel = core.selected_text();
    if !sel.trim().is_empty() {
        return Some(sel);
    }
    let block = core.sel.head.block;
    if block == TITLE {
        return None;
    }
    let text = core.text_of(block)?.text.clone();
    if text.trim().is_empty() {
        return None;
    }
    core.sel = Selection {
        anchor: Pos::new(block, 0),
        head: Pos::new(block, text.len()),
    };
    Some(text)
}

pub fn extract_selection_to_card(
    me: &mut BoardView,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) {
    if me.app.view_mode_enabled {
        return;
    }
    let Some((card_id, doc_id, target_read_only, editor)) = me
        .note_cards
        .drawer
        .as_ref()
        .map(|d| (d.card_id.clone(), d.doc_id.clone(), d.target_read_only, d.editor.clone()))
    else {
        return;
    };
    if target_read_only {
        cx.emit(BoardEvent::Toast(
            ToastTone::Info,
            pick("Document is locked — unlock it before editing", "文档已锁定，请先解锁再编辑").to_string(),
        ));
        return;
    }
    if shared_store(cx).is_some_and(|s| s.is_encrypted(&doc_id) || s.enclosing_vault(&doc_id).is_some()) {
        cx.emit(BoardEvent::Toast(
            ToastTone::Info,
            crate::settings::tr("加密文档不支持直接抽取为白板卡片，以避免摘要明文泄露", "Encrypted notes cannot be extracted to whiteboard cards to prevent plaintext excerpts").to_string(),
        ));
        return;
    }

    let (selected, source_plain, prefer_markdown) = editor.update(cx, |e, _| {
        let plain = e.core.committed_doc().plain_text();
        let md = e.core.markdown;
        let sel = extract_text_from_core(&mut e.core);
        (sel, plain, md)
    });

    let Some(selected) = selected else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Info,
            pick(
                "Select text or place cursor in a paragraph to extract",
                "请先选中文字或将光标放在段落中以抽取",
            )
            .to_string(),
        ));
        return;
    };

    let Some(payload) = build_extracted_note_payload(&source_plain, &selected, None) else {
        return;
    };

    let parent_folder = note_parent_folder(&doc_id, cx);
    let Some((new_doc_id, new_rel_path, _, _)) = create_store_note(
        &payload.title,
        &payload.body_markdown,
        prefer_markdown,
        parent_folder.as_deref(),
        cx,
    ) else {
        cx.emit(BoardEvent::Toast(
            ToastTone::Error,
            pick("Could not create note file in library", "无法在文档库中创建笔记文件").to_string(),
        ));
        return;
    };
    let persisted_new = true;

    let actual_stem = Path::new(&new_rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());
    let backlink_wikilink = match actual_stem {
        Some(stem) if stem != payload.title => format!("[[{}|{}]]", stem, payload.title),
        Some(stem) => format!("[[{}]]", stem),
        None => payload.backlink_wikilink.clone(),
    };
    let link_id = new_doc_id.clone();
    let link_title = payload.title.clone();
    editor.update(cx, |e, cx| {
        let inserted = !prefer_markdown
            && persisted_new
            && e.core
                .insert_doc_link(&InlineDocLink {
                    id: link_id,
                    title: link_title,
                })
                .is_some();
        if !inserted {
            e.core.insert_text(&backlink_wikilink);
        }
        e.changed(window, cx);
    });
    if let Some(d) = me.note_cards.drawer.as_mut() {
        d.dirty = true;
    }
    if !save_drawer(me, cx) {
        return;
    }

    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let Some(res) = extract_to_note_card(
        &mut me.scene,
        Some(&card_id),
        &source_plain,
        &selected,
        &new_doc_id,
        &new_rel_path,
        None,
        None,
        me.app.zoom,
        &hooks,
    ) else {
        return;
    };
    let new_card_id = res.card.id.clone();
    super::tools::selection::select_only(me, std::slice::from_ref(&new_card_id), false);
    me.commit(Some(CaptureUpdateAction::Immediately), cx);
    ensure_element_visible(me, &new_card_id, cx);
    open_drawer(me, &new_card_id, window, cx);
    cx.emit(BoardEvent::Toast(
        ToastTone::Info,
        pick("Extracted to whiteboard card", "已抽取为白板卡片").to_string(),
    ));
}

pub fn active_port_card(me: &BoardView) -> Option<&Element> {
    if me.app.view_mode_enabled || me.text.is_some() || me.multi.is_some() {
        return None;
    }
    if matches!(
        me.gesture,
        Some(Gesture::Select(_) | Gesture::Shape(_) | Gesture::FreeDraw(_) | Gesture::Lasso(_))
    ) {
        return None;
    }
    if let Some(id) = me.note_cards.hovered_card.as_deref()
        && let Some(e) = me
            .scene
            .get_non_deleted_element(id)
            .filter(|e| is_note_card(e) && !e.locked)
    {
        return Some(e);
    }
    let sel = me.selected_elements();
    if sel.len() == 1 && is_note_card(sel[0]) && !sel[0].locked {
        return Some(sel[0]);
    }
    None
}

pub fn hover(me: &mut BoardView, p: [f64; 2], cx: &mut Context<BoardView>) -> Option<CursorStyle> {
    let prev_card = me.note_cards.hovered_card.clone();
    let prev_port = me.note_cards.hovered_port.clone();
    let prev_ctrl = me.note_cards.hovered_control.clone();

    let mut next_port: Option<(String, CardPort)> = None;
    if let Some(card) = active_port_card(me).cloned()
        && let Some(port) = card_port_at(&card, p, me.app.zoom)
    {
        next_port = Some((card.id.clone(), port));
    }

    let hit_card = me
        .element_at(p, false, false)
        .filter(|e| is_note_card(e))
        .cloned();
    let next_card = next_port
        .as_ref()
        .map(|(id, _)| id.clone())
        .or_else(|| hit_card.as_ref().map(|e| e.id.clone()));

    let next_ctrl = hit_card
        .as_ref()
        .and_then(|e| card_control_at(e, p).map(|c| (e.id.clone(), c)));

    me.note_cards.hovered_card = next_card;
    me.note_cards.hovered_port = next_port.clone();
    me.note_cards.hovered_control = next_ctrl.clone();

    if me.note_cards.hovered_card != prev_card
        || me.note_cards.hovered_port != prev_port
        || me.note_cards.hovered_control != prev_ctrl
    {
        cx.notify();
    }

    if next_port.is_some() || next_ctrl.is_some() {
        return Some(CursorStyle::PointingHand);
    }
    None
}

pub fn down(me: &mut BoardView, p: [f64; 2], cx: &mut Context<BoardView>) -> bool {
    if me.app.view_mode_enabled {
        if let Some(e) = me.element_at(p, false, true).filter(|e| is_note_card(e)).cloned()
            && let Some(CardControl::OpenTab) = card_control_at(&e, p)
        {
            me.note_cards.pressed_control = Some((e.id, CardControl::OpenTab, me.pointer));
            return true;
        }
        return false;
    }
    if let Some(card) = active_port_card(me).cloned()
        && let Some(port) = card_port_at(&card, p, me.app.zoom)
    {
        me.note_cards.port_press = Some(PortPress {
            card_id: card.id,
            port,
            origin_screen: me.pointer,
        });
        me.gesture = Some(Gesture::CardPort);
        cx.notify();
        return true;
    }
    if let Some(e) = me.element_at(p, false, false).filter(|e| is_note_card(e)).cloned()
        && let Some(ctrl) = card_control_at(&e, p)
    {
        me.note_cards.pressed_control = Some((e.id, ctrl, me.pointer));
        return true;
    }
    false
}

pub fn drag_port(
    me: &mut BoardView,
    p: [f64; 2],
    screen_pos: Point<Pixels>,
    mods: Mods,
    cx: &mut Context<BoardView>,
) -> Option<Gesture> {
    let press = me.note_cards.port_press.clone()?;
    let d = screen_pos - press.origin_screen;
    if (f32::from(d.x).hypot(f32::from(d.y)) as f64) < DRAGGING_THRESHOLD {
        return Some(Gesture::CardPort);
    }
    me.note_cards.port_press = None;
    let card = me.scene.get_non_deleted_element(&press.card_id).cloned()?;
    let anchor = card_port_anchor(&card, press.port);
    let stroke = note_card_data(&card)
        .map(|d| resolve_card_colors(&d.color).1)
        .unwrap_or_else(|| me.app.current_item_stroke_color.clone());
    let mut o = me.current_opts(ElementType::Arrow, anchor[0], anchor[1]);
    o.stroke_color = stroke;
    o.roughness = 0.;
    o.frame_id = card.frame_id.clone();
    o.roundness = Some(Roundness {
        kind: roundness::PROPORTIONAL_RADIUS,
        value: None,
    });
    let el = new_arrow_element(
        o,
        vec![[0., 0.], [p[0] - anchor[0], p[1] - anchor[1]]],
        None,
        me.app.current_item_end_arrowhead.or(Some(super::types::Arrowhead::Arrow)),
        false,
        None,
    );
    let aid = el.id.clone();
    me.scene.insert_element(el);
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let ctx = BindingCtx {
        hooks: &hooks,
        ..BindingCtx::from_app(&me.app)
    };
    bind_or_unbind_binding_element(
        &aid,
        &PointsPositionUpdates::from([(0, PointUpdate::at([0., 0.]))]),
        anchor,
        &mut me.scene,
        &ctx,
        &BindOpts {
            new_arrow: true,
            initial_binding: true,
            ..Default::default()
        },
    );
    let mut le = LinearElementEditor::new(&aid, &mut me.scene, false);
    if let Some(l) = &mut le {
        l.selected_points_indices = Some(vec![1]);
        l.initial_state.last_clicked_point = 1;
        l.initial_state.origin = Some(anchor);
    }
    me.app.bind_mode = BindMode::Orbit;
    me.suggested = Some(SuggestedBinding {
        element: card.id,
        mid_point: Some(anchor),
    });
    me.app.selected_element_ids = BTreeSet::from([aid.clone()]);
    me.app.selected_group_ids.clear();
    me.set_linear(le);
    let g = super::tools::linear::LinearGesture {
        id: aid,
        origin: anchor,
        dragged: true,
        multi_click: false,
    };
    super::tools::linear::drag(me, g, p, mods, cx)
}

pub fn up_port(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) {
    let Some(press) = me.note_cards.port_press.take() else {
        return;
    };
    create_linked_child_note(me, &press.card_id, press.port.direction(), window, cx);
}

pub fn release_control(
    me: &mut BoardView,
    pos: Point<Pixels>,
    cx: &mut Context<BoardView>,
) -> bool {
    let Some((id, ctrl, from)) = me.note_cards.pressed_control.take() else {
        return false;
    };
    let d = pos - from;
    if (f32::from(d.x).hypot(f32::from(d.y)) as f64) > DRAGGING_THRESHOLD {
        return true;
    }
    let p = me.scene_point(pos);
    let Some(e) = me.scene.get_non_deleted_element(&id).cloned() else {
        return true;
    };
    if card_control_at(&e, p) == Some(ctrl) {
        match ctrl {
            CardControl::Collapse => toggle_collapse(me, &id, cx),
            CardControl::OpenTab => open_note_in_tab(me, &id, cx),
        }
    }
    true
}

pub fn double_click(
    me: &mut BoardView,
    p: [f64; 2],
    window: &mut Window,
    cx: &mut Context<BoardView>,
) -> bool {
    let Some(card) = me
        .element_at(p, false, true)
        .filter(|e| is_note_card(e))
        .cloned()
    else {
        return false;
    };
    if card_control_at(&card, p).is_some() {
        return true;
    }
    open_drawer(me, &card.id, window, cx);
    true
}

pub(crate) fn drawer_width(me: &BoardView) -> f32 {
    me.note_cards.drawer_width.unwrap_or(DRAWER_DEFAULT_W)
}

pub(crate) fn card_toolbar_position(
    card_screen: Bounds<Pixels>,
    canvas_bounds: Bounds<Pixels>,
    bar_w: f32,
) -> (f32, f32) {
    let rel_x = f32::from(card_screen.origin.x - canvas_bounds.origin.x)
        + f32::from(card_screen.size.width) / 2.
        - bar_w / 2.;
    let rel_y = f32::from(card_screen.origin.y - canvas_bounds.origin.y) - 46.;
    let max_x = (f32::from(canvas_bounds.size.width) - bar_w - 12.).max(12.);
    let x = rel_x.clamp(12., max_x);
    let y = if rel_y < 64. {
        (f32::from(card_screen.bottom() - canvas_bounds.origin.y) + 12.)
            .min((f32::from(canvas_bounds.size.height) - 56.).max(64.))
    } else {
        rel_y
    };
    (x, y)
}

pub(crate) fn card_toolbar(me: &BoardView, cx: &mut Context<BoardView>) -> Option<Div> {
    if me.app.view_mode_enabled
        || me.menu.is_some()
        || me.note_cards.picker.is_some()
        || super::chrome::pop(cx).is_some()
    {
        return None;
    }
    if matches!(me.gesture, Some(Gesture::Select(ref g)) if g.dragged || g.resize.is_some()) {
        return None;
    }
    let sel = me.selected_elements();
    let [card] = sel.as_slice() else {
        return None;
    };
    if !is_note_card(card) || card.locked {
        return None;
    }
    let data = note_card_data(card)?;
    let card_id = card.id.clone();
    let [x1, y1, x2, y2, ..] = get_element_absolute_coords(card, &me.scene, false);
    let screen = me.view().rect([x1, y1, x2, y2]);
    let canvas_bounds = me.bounds.get();
    if !screen.intersects(&canvas_bounds) {
        return None;
    }
    let (x, y) = card_toolbar_position(screen, canvas_bounds, 316.);
    let fg = design::color::foreground();
    let active_bg = data.color.to_ascii_lowercase();

    let edit_id = card_id.clone();
    let collapse_id = card_id.clone();
    let child_id = card_id.clone();
    let open_id = card_id.clone();

    let mut dots = div().flex().items_center().gap(px(4.)).px(px(4.));
    for (i, tint) in NOTE_CARD_PALETTE.iter().enumerate() {
        let on = active_bg == tint.bg || active_bg == tint.id;
        let cid = card_id.clone();
        let bg_hex = tint.bg;
        let fill = super::render::color(super::color::color_or_black(tint.bg), 1.);
        let ring = super::render::color(super::color::color_or_black(tint.accent), 1.);
        dots = dots.child(
            div()
                .id(("board-nc-dot", i))
                .size(px(16.))
                .rounded_full()
                .bg(fill)
                .border(px(if on { 2. } else { 1. }))
                .border_color(ring)
                .cursor_control()
                .on_click(cx.listener(move |me, _, _, cx| set_card_color(me, &cid, bg_hex, cx))),
        );
    }

    let bar = super::chrome::bar("board-note-card-bar")
        .child(
            Button::ghost("board-nc-edit")
                .sized(ButtonSize::Sm)
                .icon("pen-line")
                .label(pick("Edit", "编辑"))
                .ex_tip(pick("Edit note in side drawer", "在侧边栏编辑笔记"), Some("Enter"))
                .on_click(cx.listener(move |me, _, window, cx| open_drawer(me, &edit_id, window, cx))),
        )
        .child(super::chrome::rule())
        .child(dots)
        .child(super::chrome::rule())
        .child(
            Button::ghost("board-nc-collapse")
                .sized(ButtonSize::Sm)
                .child(design::icon(
                    if data.collapsed { "chevrons-up-down" } else { "chevrons-down-up" },
                    15.,
                    fg,
                ))
                .ex_tip(
                    if data.collapsed {
                        pick("Expand card", "展开卡片")
                    } else {
                        pick("Collapse card", "折叠卡片")
                    },
                    None,
                )
                .on_click(cx.listener(move |me, _, _, cx| toggle_collapse(me, &collapse_id, cx))),
        )
        .child(
            Button::ghost("board-nc-child")
                .sized(ButtonSize::Sm)
                .child(design::icon("plus", 15., fg))
                .ex_tip(
                    pick("Create linked child card", "新建关联子卡片"),
                    Some(&super::chrome::shortcut("CtrlOrCmd+Enter")),
                )
                .on_click(cx.listener(move |me, _, window, cx| {
                    create_linked_child_note(me, &child_id, LinkDirection::Right, window, cx)
                })),
        )
        .child(
            Button::ghost("board-nc-open")
                .sized(ButtonSize::Sm)
                .child(design::icon("expand", 15., fg))
                .ex_tip(pick("Open note in tab", "在新标签页打开"), None)
                .on_click(cx.listener(move |me, _, _, cx| open_note_in_tab(me, &open_id, cx))),
        );

    Some(div().absolute().left(px(x)).top(px(y)).child(bar))
}

fn hint(k: &str, what: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(KbdGroup::new(vec![vec![k.to_string()]]))
        .child(what)
}

pub(crate) fn picker_modal(
    me: &mut BoardView,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) -> Option<AnyElement> {
    let open = me.note_cards.picker.is_some();
    me.note_cards
        .picker_focus
        .get_or_insert_with(|| design::DialogFocus::new(cx))
        .sync(open, window, cx);
    let p = me.note_cards.picker.as_ref()?;
    let g = design::geo();
    let fh = p.field.read(cx).focus_handle(cx);
    design::focus::autofocus(&fh);
    let q = p.field.read(cx).text.clone();
    let matched = filter_library_notes(&p.notes, &q);
    let selected = p.selected.min(matched.len());
    let at = p.at;

    let field = Field::new("board-nc-picker-field")
        .focused(fh.is_focused(window))
        .child(design::icon("search", 16., design::color::muted_foreground()))
        .child(div().flex_1().min_w_0().child(p.field.clone()));

    let hints = div()
        .flex()
        .gap(px(16.))
        .text_size(px(g.text_xs))
        .text_color(design::color::muted_foreground())
        .child(hint("↑↓", pick("Select", "选择")))
        .child(hint("↵", pick("Add Card", "添加卡片")))
        .child(hint("Esc", pick("Close", "关闭")));

    let create_label = if q.trim().is_empty() {
        pick("Create Blank Note Card", "新建空白笔记卡片").to_string()
    } else {
        format!(
            "{}: {}",
            pick("Create Note Card", "新建笔记卡片"),
            q.trim()
        )
    };
    let q_for_create = q.clone();
    let mut list = div()
        .id("board-nc-picker-list")
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .track_scroll(&p.scroll)
        .max_h(px((f32::from(window.viewport_size().height) * 0.48).max(180.)))
        .mx(px(-design::menu::PAD))
        .child(
            MenuItem::new("board-nc-picker-new")
                .icon("plus")
                .label(create_label)
                .selected(selected == 0)
                .on_mouse_move(cx.listener(|me, _: &MouseMoveEvent, _, cx| {
                    if let Some(p) = &mut me.note_cards.picker
                        && p.selected != 0
                    {
                        p.selected = 0;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |me, _, window, cx| {
                    close_picker(me, cx);
                    create_blank_note_card(me, at, q_for_create.trim(), window, cx);
                })),
        );

    if matched.is_empty() && !p.notes.is_empty() {
        list = list.child(
            div()
                .py(px(16.))
                .px(px(12.))
                .text_size(px(g.text_xs))
                .text_color(design::color::muted_foreground())
                .child(pick("No matching library notes", "没有匹配的笔记")),
        );
    }

    for (row_idx, &idx) in matched.iter().enumerate() {
        let item = p.notes[idx].clone();
        let row_num = row_idx + 1;
        let path_hint = item
            .rel_path
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_default();
        let icon_name = if item.markdown { "doc-md" } else { "doc" };
        let item_click = item.clone();
        list = list.child(
            MenuItem::new(("board-nc-picker-row", row_num))
                .icon(icon_name)
                .label(item.title.clone())
                .selected(selected == row_num)
                .when(!path_hint.is_empty(), |d| {
                    d.child(
                        div()
                            .max_w(px(180.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(g.text_xs))
                            .text_color(design::color::muted_foreground())
                            .child(path_hint),
                    )
                })
                .on_mouse_move(cx.listener(move |me, _: &MouseMoveEvent, _, cx| {
                    if let Some(p) = &mut me.note_cards.picker
                        && p.selected != row_num
                    {
                        p.selected = row_num;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |me, _, window, cx| {
                    close_picker(me, cx);
                    insert_note_card(me, &item_click, at, window, cx);
                })),
        );
    }

    let board = cx.entity().downgrade();
    let scope = me.note_cards.picker_focus.as_ref().unwrap();
    let dialog = Dialog::new("board-note-card-picker")
        .w(px(540.))
        .max_w_full()
        .title(pick("Add Note Card", "添加笔记卡片"))
        .keys(
            scope,
            move |_, cx| {
                let _ = board.update(cx, close_picker);
            },
            None::<fn(&mut Window, &mut App)>,
        )
        .child(field)
        .child(hints)
        .child(list);

    Some(
        super::chrome::help::modal(
            "board-note-card-picker",
            dialog,
            true,
            close_picker,
            cx,
        )
        .into_any_element(),
    )
}

pub(crate) fn drawer_panel(
    me: &BoardView,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) -> Option<AnyElement> {
    let d = me.note_cards.drawer.as_ref()?;
    let board_w = f32::from(me.bounds.get().size.width);
    let avail = if board_w > 1. { board_w } else { f32::from(window.viewport_size().width) };
    let max_w = (avail - 80.).max(DRAWER_MIN_W).min(avail);
    let w = drawer_width(me).min(max_w);
    let card_id = d.card_id.clone();
    let card_data = me
        .scene
        .get_non_deleted_element(&card_id)
        .and_then(note_card_data);
    let accent_hex = card_data
        .as_ref()
        .map(|cd| resolve_card_colors(&cd.color).1)
        .unwrap_or_else(|| default_card_tint().accent.to_string());
    let accent = super::render::color(super::color::color_or_black(&accent_hex), 1.);
    let title = {
        let t = d.editor.read(cx).core.committed_doc().title.text.clone();
        if t.trim().is_empty() {
            pick("Untitled Note", "未命名笔记").to_string()
        } else {
            t
        }
    };
    let fg = design::color::foreground();
    let dragging = me.note_cards.drawer_grip.is_some();

    let grip = div()
        .id("board-nc-drawer-grip")
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(-3.))
        .w(px(6.))
        .cursor(CursorStyle::ResizeLeftRight)
        .group("board-nc-drawer-grip")
        .child(
            div()
                .mx_auto()
                .w(px(2.))
                .h_full()
                .when(dragging, |s| s.bg(design::color::ring()))
                .when(!dragging, |s| {
                    s.group_hover("board-nc-drawer-grip", |g| g.bg(design::color::ring()))
                }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |me, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if ev.click_count >= 2 {
                    me.note_cards.drawer_width = None;
                } else {
                    me.note_cards.drawer_grip = Some((f32::from(ev.position.x), w));
                }
                cx.notify();
            }),
        )
        .when(dragging, |el| {
            let (a, b) = (cx.weak_entity(), cx.weak_entity());
            el.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = a.update(cx, |me, cx| {
                                    let Some((x0, w0)) = me.note_cards.drawer_grip else {
                                        return;
                                    };
                                    let max = (f32::from(window.viewport_size().width) - 220.)
                                        .max(DRAWER_MIN_W);
                                    me.note_cards.drawer_width = Some(
                                        (w0 + x0 - f32::from(ev.position.x))
                                            .clamp(DRAWER_MIN_W, max),
                                    );
                                    cx.notify();
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = b.update(cx, |me, cx| {
                                    me.note_cards.drawer_grip = None;
                                    cx.notify();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
        });

    let child_id = card_id.clone();
    let open_id = card_id.clone();
    let head = div()
        .id("board-nc-drawer-head")
        .flex_none()
        .h(px(46.))
        .px(px(14.))
        .border_b_1()
        .border_color(design::color::border())
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_none().size(px(10.)).rounded_full().bg(accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title),
        )
        .when(!me.app.view_mode_enabled && !d.target_read_only, |h| {
            h.child(
                Button::outline("board-nc-extract")
                    .sized(ButtonSize::Sm)
                    .icon("sparkles")
                    .label(pick("Extract to Card", "抽取为白板卡片"))
                    .ex_tip(
                        pick(
                            "Extract selection or current paragraph into a linked whiteboard card with [[backlink]]",
                            "将选中内容或当前段落抽取为独立白板卡片并插入反向链接",
                        ),
                        None,
                    )
                    .on_click(cx.listener(|me, _, window, cx| {
                        extract_selection_to_card(me, window, cx)
                    })),
            )
            .child(
                Button::ghost("board-nc-drawer-child")
                    .sized(ButtonSize::Sm)
                    .child(design::icon("plus", 15., fg))
                    .ex_tip(pick("Create linked child card", "新建关联子卡片"), None)
                    .on_click(cx.listener(move |me, _, window, cx| {
                        create_linked_child_note(me, &child_id, LinkDirection::Right, window, cx)
                    })),
            )
        })
        .child(
            Button::ghost("board-nc-drawer-open")
                .sized(ButtonSize::Sm)
                .child(design::icon("expand", 15., fg))
                .ex_tip(pick("Open in new tab", "在新标签页打开"), None)
                .on_click(cx.listener(move |me, _, _, cx| open_note_in_tab(me, &open_id, cx))),
        )
        .child(
            Button::ghost("board-nc-drawer-close")
                .sized(ButtonSize::Sm)
                .child(design::icon("x", 15., fg))
                .ex_tip(pick("Close", "关闭"), Some("Esc"))
                .on_click(cx.listener(|me, _, window, cx| {
                    close_drawer(me, cx);
                    me.focus(window, cx);
                })),
        );

    let panel = super::chrome::eat(
        div()
            .id("board-nc-drawer")
            .key_context("BoardDrawer")
            .occlude()
            .relative()
            .w(px(w))
            .h_full()
            .bg(design::color::background())
            .border_l_1()
            .border_color(design::color::border())
            .shadow(design::shadow::plane())
            .flex()
            .flex_col()
            .child(grip)
            .child(head)
            .child(
                div()
                    .id("board-nc-drawer-editor")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(d.editor.clone()),
            ),
    );

    Some(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .child(panel)
            .into_any_element(),
    )
}

pub(crate) fn run_action(
    me: &mut BoardView,
    action: &BoardAction,
    window: &mut Window,
    cx: &mut Context<BoardView>,
) -> bool {
    match action {
        BoardAction::AddNoteCard(at) => {
            open_picker(me, *at, window, cx);
            true
        }
        BoardAction::EditNoteCard => {
            let sel: Vec<String> = me
                .selected_elements()
                .into_iter()
                .filter(|e| is_note_card(e))
                .map(|e| e.id.clone())
                .collect();
            if let Some(id) = sel.first() {
                open_drawer(me, id, window, cx);
            }
            true
        }
        BoardAction::ToggleNoteCardCollapse => {
            let ids: Vec<String> = me
                .selected_elements()
                .into_iter()
                .filter(|e| is_note_card(e))
                .map(|e| e.id.clone())
                .collect();
            for id in ids {
                toggle_collapse(me, &id, cx);
            }
            true
        }
        BoardAction::OpenNoteCardInTab => {
            let id = me
                .selected_elements()
                .into_iter()
                .find(|e| is_note_card(e))
                .map(|e| e.id.clone());
            if let Some(id) = id {
                open_note_in_tab(me, &id, cx);
            }
            true
        }
        BoardAction::CreateLinkedNoteCard => {
            let id = me
                .selected_elements()
                .into_iter()
                .find(|e| is_note_card(e))
                .map(|e| e.id.clone());
            if let Some(id) = id {
                create_linked_child_note(me, &id, LinkDirection::Right, window, cx);
            }
            true
        }
        BoardAction::NoteCardColor(color) => {
            let ids: Vec<String> = me
                .selected_elements()
                .into_iter()
                .filter(|e| is_note_card(e))
                .map(|e| e.id.clone())
                .collect();
            for id in ids {
                set_card_color(me, &id, color, cx);
            }
            true
        }
        BoardAction::AutoLayoutCards(mode) => {
            auto_layout(me, *mode, cx);
            true
        }
        BoardAction::RefreshNoteCards => {
            refresh_card_previews(me, cx);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fdl_core::model::{Block, BlockKind};

    #[core::prelude::v1::test]
    fn filter_library_notes_matches_title_path_and_excerpt() {
        let items = vec![
            LibraryNoteItem {
                id: "1".into(),
                rel_path: "design/whiteboard.md".into(),
                title: "Whiteboard Architecture".into(),
                excerpt: "Canvas layout and spatial grouping".into(),
                markdown: true,
                modified: 20,
            },
            LibraryNoteItem {
                id: "2".into(),
                rel_path: "daily/notes.xml".into(),
                title: "Daily Journal".into(),
                excerpt: "Remember to follow up on graph layout".into(),
                markdown: false,
                modified: 10,
            },
        ];
        assert_eq!(filter_library_notes(&items, ""), vec![0, 1]);
        assert_eq!(filter_library_notes(&items, "arch"), vec![0]);
        assert_eq!(filter_library_notes(&items, "daily/"), vec![1]);
        assert_eq!(filter_library_notes(&items, "graph"), vec![1]);
        assert!(filter_library_notes(&items, "nonexistent").is_empty());
    }

    #[core::prelude::v1::test]
    fn note_card_doc_url_round_trips_through_app_url() {
        let url = note_card_doc_url("doc-99");
        let parsed = Target::parse(&url).expect("valid app url");
        assert_eq!(
            parsed,
            Target::Doc {
                top: None,
                doc: "doc-99".into(),
                block: None,
                comment: None,
                element: None,
            }
        );
    }

    #[core::prelude::v1::test]
    fn sync_cards_for_doc_updates_all_matching_cards() {
        let c1 = create_note_card("doc-1", "a.md", "Old", "Old body", [0., 0.], [260., 180.], "paper");
        let c2 = create_note_card("doc-1", "a.md", "Old", "Old body", [320., 0.], [260., 180.], "sky");
        let c3 = create_note_card("doc-2", "b.md", "Other", "Keep", [640., 0.], [260., 180.], "sage");
        let (id1, id2, id3) = (c1.id.clone(), c2.id.clone(), c3.id.clone());
        let mut scene = super::super::scene::Scene::new(vec![c1, c2, c3]);

        let changed = sync_cards_for_doc(&mut scene, "doc-1", &id1, "renamed.md", "Updated Title", "New summary");
        assert!(changed);
        let d1 = note_card_data(scene.get_non_deleted_element(&id1).unwrap()).unwrap();
        let d2 = note_card_data(scene.get_non_deleted_element(&id2).unwrap()).unwrap();
        let d3 = note_card_data(scene.get_non_deleted_element(&id3).unwrap()).unwrap();
        assert_eq!((d1.title.as_str(), d1.excerpt.as_str(), d1.rel_path.as_str()), ("Updated Title", "New summary", "renamed.md"));
        assert_eq!((d2.title.as_str(), d2.excerpt.as_str(), d2.rel_path.as_str()), ("Updated Title", "New summary", "renamed.md"));
        assert_eq!(d3.title, "Other");
    }

    #[core::prelude::v1::test]
    fn extract_text_from_core_uses_selection_or_active_paragraph() {
        let mut doc = Document::default();
        doc.title = RichText::plain("Parent Note");
        let b1 = Block::new(BlockKind::Text, RichText::plain("Alpha paragraph to extract"));
        let b1_id = b1.id;
        doc.blocks = vec![b1];
        let mut core = Core::new(doc);
        core.sel = Selection::caret(Pos::new(b1_id, 5));

        let extracted = extract_text_from_core(&mut core).expect("paragraph fallback");
        assert_eq!(extracted, "Alpha paragraph to extract");

        core.insert_text("[[Alpha paragraph to extract]]");
        assert_eq!(
            core.text_of(b1_id).unwrap().text,
            "[[Alpha paragraph to extract]]"
        );
    }

    #[core::prelude::v1::test]
    fn card_toolbar_position_stays_inside_canvas_bounds() {
        let canvas = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(700.)));
        let top_card = Bounds::new(point(px(10.), px(10.)), size(px(200.), px(120.)));
        let (x, y) = card_toolbar_position(top_card, canvas, 316.);
        assert!(x >= 12. && x + 316. <= 1000.);
        assert!(y >= 130.);

        let mid_card = Bounds::new(point(px(400.), px(300.)), size(px(280.), px(188.)));
        let (x2, y2) = card_toolbar_position(mid_card, canvas, 316.);
        assert!(x2 >= 12. && x2 + 316. <= 1000.);
        assert!((y2 - 254.).abs() < 1.);
    }

    #[core::prelude::v1::test]
    fn created_note_card_resolves_loads_and_persists_edits() {
        let dir = fdl_core::vfs::TestDir::new("omn-board-nc").canonical();
        let mut tops = fdl_core::top_folders::TopFolders::transient();
        tops.add(&dir).unwrap();
        let mut store = SharedStore::with_top_folders(tops);

        let (doc_id, rel_path, title, _) = create_note_in_store(
            &mut store,
            "Fresh Card",
            "Initial paragraph content",
            true,
            None,
        )
        .expect("note created");
        assert_eq!(title, "Fresh Card");
        assert!(!rel_path.is_empty());

        let loaded = load_note_from_store(&store, &doc_id, &rel_path, false)
            .expect("immediately resolvable from listed cache");
        assert_eq!(loaded.doc_id, doc_id);
        assert_eq!(loaded.doc.title.text, "Fresh Card");
        assert!(loaded.doc.plain_text().contains("Initial paragraph content"));

        let mut edited = loaded.doc;
        edited.blocks.push(Block::new(
            BlockKind::Text,
            RichText::plain("Edited inside whiteboard drawer"),
        ));
        let meta = store
            .with(Some(&doc_id), |s| s.save_editor(&doc_id, &edited))
            .expect("save persisted");
        assert!(!meta.rel.is_empty());

        store.forget_loaded(&doc_id);
        let reloaded = load_note_from_store(&store, &doc_id, "", false)
            .expect("reloaded from store");
        assert!(
            reloaded
                .doc
                .plain_text()
                .contains("Edited inside whiteboard drawer")
        );

        let mut uncached_tops = fdl_core::top_folders::TopFolders::transient();
        uncached_tops.add(&dir).unwrap();
        let uncached_store = SharedStore::with_top_folders(uncached_tops);
        let direct = load_note_from_store(&uncached_store, &doc_id, "", false)
            .expect("direct file_path fallback works even before list()");
        assert!(
            direct
                .doc
                .plain_text()
                .contains("Edited inside whiteboard drawer")
        );
    }

    #[core::prelude::v1::test]
    fn doc_preview_snapshot_reflects_merged_document_fields() {
        let mut merged = Document::default();
        merged.title = RichText::plain("Merged External Title");
        merged.icon = Some("🌿".into());
        merged.blocks = vec![Block::new(
            BlockKind::Text,
            RichText::plain("Combined local and remote edits"),
        )];
        let (title, plain, excerpt, icon) = doc_preview_snapshot(&merged);
        assert_eq!(title, "Merged External Title");
        assert!(plain.contains("Combined local and remote edits"));
        assert!(excerpt.contains("Combined local and remote edits"));
        assert_eq!(icon.as_deref(), Some("🌿"));
    }
}
