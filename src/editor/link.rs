use super::core::{EditKind, Pos, Selection, TITLE};
use super::overlays::{Tool, at, row};
use super::view::{Editor, Mark, Menu};
use crate::settings::text;
use crate::shortcuts::hint;
use crate::model::*;
use crate::editor_ui::{TipExt, ToastKind, icon};
use crate::design::{Button, ButtonSize, Field, FieldSize, MenuItem, MenuLabel, MenuSeparator, Popover, Separator, color};
use gpui::{prelude::FluentBuilder, *};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;
use std::time::Duration;

const PROTO: &str = "(?:https?|s?ftp|ftps|nfs|vscode|svn|git)";
const PCT: &str = "%[0-9a-f]{2}";
const PORT: &str = "(?::[0-9]{2,5})?";
const TLD: &str = "[a-z\\-]{2,15}";
const IPV4: &str = r"(?:(?:[0-9]|[1-9][0-9]|1[0-9]{2}|2[0-4][0-9]|25[0-5])\.){3}(?:2[0-4][0-9]|25[0-5]|1[0-9]{2}|[1-9][0-9]|[0-9])";
const LABELS: &str = r"(?:[\-A-Z0-9_+~#@]+\.)+";
const HOST: &str = r"[\-A-Z0-9_+#@]+";
const EMAIL: &str = r"[0-9A-Za-z_.!#$%&'*+,\-./=?^`{|}~]+@[A-Za-z0-9_.\-]+\.";
const EMAIL_TLDS: &str = "com|org|net|int|edu|gov|mil|ac|ad|ae|af|ag|ai|al|am|an|ao|aq|ar|as|at|au|aw|ax|az|ba|bb|bd|be|bf|bg|bh|bi|bj|bm|bn|bo|br|bs|bt|bv|bw|by|bz|ca|cc|cf|cg|ch|ci|ck|cl|cm|cn|co|cr|cu|cv|cw|cx|cy|cz|de|dj|dk|dm|do|dz|ec|ee|eg|eh|er|es|et|eu|fi|fj|fk|fm|fo|fr|ga|gb|gd|ge|gf|gh|gi|gl|gm|gn|gp|gr|gs|gt|gu|gw|gy|hk|hm|hn|hr|ht|hu|id|ie|il|im|in|io|iq|ir|is|it|jm|jo|jp|ke|kg|kh|ki|km|kn|kp|kr|kw|ky|kz|la|lb|lc|li|lk|lr|ls|lt|lu|lv|ly|ma|mc|md|me|mf|mg|mh|mk|ml|mm|mn|mo|mp|mq|mr|ms|mt|mu|mv|mw|mx|my|mz|na|nc|ne|nf|ng|ni|nl|no|np|nr|nu|nz|om|pa|pe|pf|pg|ph|pk|pl|pm|pn|pr|ps|pt|pw|py|qa|re|ro|rs|ru|rw|sa|sb|sc|sd|se|sg|sh|si|sj|sk|sl|sm|sn|so|sr|ss|st|su|sv|sx|sy|sz|tc|td|tf|tg|th|tj|tk|tl|tm|tn|to|tp|tr|tt|tv|tw|tz|ua|ug|uk|um|us|uy|uz|va|vc|ve|vg|vi|vn|vu|wf|ws|ye|yt|za|zm|zw|site|top|wtf|xxx|xyz|cloud|engineering|help|one";

fn tail() -> String {
    format!(r"(?:[/#?](?:[\-A-Z0-9@:_+.~#?&'/=;$,!*\[\](){{}}^|<>]|{PCT})*(?:[\-A-Z0-9&@#/=~()_|]|{PCT})?)?")
}

fn url_rules(lenient_host: bool) -> String {
    let c = tail();
    let l = format!(r"(?-u:\b){c}");
    let u = format!(r"(?:(?:{PROTO}://)?localhost{PORT}|{PROTO}://{IPV4}{PORT}){l}");
    let host = if lenient_host {
        format!(r"(?:{PROTO}://)?{LABELS}{TLD}{PORT}{l}")
    } else {
        format!(r"(?:{PROTO}://{LABELS}{TLD}|{LABELS}(?:com|cn|tk|de|net|org|uk|info|nl|ru|hk)){PORT}{l}")
    };
    let v = format!(r"{PROTO}://{HOST}{PORT}{c}");
    let w = format!(r"{PROTO}://{HOST}{PORT}{l}");
    format!("{host}|{u}|{v}|{w}")
}

static EMAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)^(?:mailto:{EMAIL}{TLD}|{EMAIL}(?:{EMAIL_TLDS}))(?-u:\b)")).unwrap());
static EMAIL_FULL: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)^(?:mailto:{EMAIL}{TLD}|{EMAIL}(?:{EMAIL_TLDS}))(?-u:\b)$")).unwrap());
static INPUT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i)^(?:{})$", url_rules(true))).unwrap());
static CONTAINS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i){}", url_rules(false))).unwrap());
static SCHEME_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i)^(?:{PROTO}|mailto):")).unwrap());

fn is_data(s: &str) -> bool {
    s.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"))
}

fn is_email(s: &str) -> bool {
    !is_data(s) && EMAIL_RE.is_match(s)
}

pub fn is_link_input(s: &str) -> bool {
    (!is_data(s) && EMAIL_FULL.is_match(s)) || INPUT_RE.is_match(s)
}

pub fn is_anchor_input(s: &str) -> bool {
    s.len() > 1 && s.starts_with('#')
}

pub fn contains_url(s: &str) -> bool {
    is_email(s) || CONTAINS_RE.is_match(s)
}

pub fn normalize(s: &str) -> String {
    if SCHEME_RE.is_match(s) {
        s.to_string()
    } else if is_email(s) {
        format!("mailto:{s}")
    } else {
        format!("http://{s}")
    }
}

fn openable(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| ["http", "https", "mailto", "vscode"].iter().any(|s| s.eq_ignore_ascii_case(scheme)))
        && !url.chars().any(char::is_control)
}

pub(crate) fn follow(cx: &mut App, url: &str) -> bool {
    if crate::external_link::local_path(url).is_some() || crate::external_link::app_scheme(url).is_some() { crate::external_link::follow(cx, url) }
    else { open(cx, &normalize(url)) }
}

pub(crate) fn stored(s: &str) -> String {
    let outside = (!is_link_input(s) || crate::external_link::local_path(s).is_some()).then(|| crate::external_link::link_input(s)).flatten();
    outside.unwrap_or_else(|| normalize(s))
}

pub(crate) fn not_opened() -> &'static str { crate::settings::tr("这种链接不能直接打开", "This kind of link can't be opened directly") }

pub(crate) fn open(cx: &mut App, url: &str) -> bool {
    if !openable(url) { return false; }
    #[cfg(target_os = "macos")]
    {
        let app = crate::settings::prefs().browser;
        if !app.is_empty()
            && std::process::Command::new("open")
                .arg("-a")
                .arg(&app)
                .arg(url)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        {
            return true;
        }
    }
    cx.open_url(url);
    true
}

pub fn link_at(t: &RichText, offset: usize) -> Option<(Range<usize>, String)> {
    let mut cur: Option<(Range<usize>, String)> = None;
    for (r, m) in t.spans() {
        let joins = matches!((&cur, &m.link), (Some((cr, u)), Some(l)) if cr.end == r.start && u == l);
        if joins {
            cur.as_mut().unwrap().0.end = r.end;
            continue;
        }
        if cur.as_ref().is_some_and(|(cr, _)| cr.contains(&offset)) {
            break;
        }
        cur = m.link.clone().map(|l| (r, l));
    }
    cur.filter(|(r, _)| r.contains(&offset))
}

type LinkRef = (BlockId, Range<usize>);

const TAG_CLICK: &str = "\u{0}tag:";

const CARD_DELAY: Duration = Duration::from_millis(1000);
const CARD_W: f32 = 8. + 184. + 8. + 32. + 32. + 9. + 32. + 8.;
const CARD_H: f32 = 40.;
const CARD_MORE_X: f32 = CARD_W - 8. - 24.;
const SUBMENU_W: f32 = crate::design::menu_w::SM;

#[derive(Default)]
pub struct LinkUi {
    pub(super) target: Option<LinkRef>,
    pub(super) tag: Option<LinkRef>,
    pub(super) card: Option<LinkRef>,
    over: [bool; 3],
    pub(super) more: bool,
    pending: Option<(Option<LinkRef>, Task<()>)>,
    more_task: Option<Task<()>>,
    shown: u64,
    orig: (String, String),
    pub(super) click: Option<String>,
    tb_over: Vec<usize>,
    tb_task: Option<Task<()>>,
}

impl Editor {

    pub fn open_link_panel(&mut self, block: BlockId, range: Range<usize>, only_link: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.core.text_of(block) else { return };
        let range = range.start.min(t.len())..range.end.min(t.len());
        let text = t.text[range.clone()].to_string();
        let link = link_at(t, range.start).filter(|(r, _)| r.end >= range.end).map(|(_, l)| l).unwrap_or_default();
        self.hide_link_card(cx);
        self.link_ui.orig = (text.clone(), link.clone());
        for f in [&self.link_text_field, &self.link_field] {
            f.update(cx, |f, _| {
                f.size = 13.;
                f.line_height = 20.;
            });
        }
        self.link_text_field.update(cx, |f, cx| f.set_text(&text, cx));
        self.link_field.update(cx, |f, cx| f.set_text(&link, cx));
        self.menu = Some(Menu::Link { block, range, only_link });
        let field = if !only_link && text.is_empty() {
            &self.link_text_field
        } else if !only_link && text == link {
            self.link_text_field.update(cx, |f, cx| f.select_all_text(cx));
            &self.link_text_field
        } else {
            &self.link_field
        };
        let fh = field.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
    }

    pub fn link_from_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.in_block_mode() {
            fn first_linkable(b: &Block) -> Option<BlockId> {
                if b.kind.has_text() && !matches!(b.kind, BlockKind::Code { .. }) {
                    return Some(b.id);
                }
                b.children.iter().find_map(first_linkable)
            }
            let target = self.core.selected_blocks().into_iter().find_map(|id| self.core.block(id).and_then(first_linkable));
            let Some(block) = target else { return };
            let len = self.core.len_of(block);
            self.core.clear_block_sel();
            if len == 0 {
                return self.open_link_panel(block, 0..0, false, window, cx);
            }
            return self.open_link_panel(block, 0..len, true, window, cx);
        }
        let (s, e) = self.core.ordered();
        if s.block == TITLE || self.core.is_code(s.block) {
            return;
        }
        self.core.clear_block_sel();
        if s == e {
            let r = self.core.text_of(s.block).and_then(|t| link_at(t, s.offset)).map(|(r, _)| r);
            return match r {
                Some(r) => self.open_link_panel(s.block, r, false, window, cx),
                None => self.open_link_panel(s.block, s.offset..s.offset, false, window, cx),
            };
        }
        let end = if s.block == e.block { e.offset } else { self.core.len_of(s.block) };
        self.open_link_panel(s.block, s.offset..end, true, window, cx);
    }

    pub(super) fn link_input_ok(&self, cx: &App) -> bool {
        let link = self.link_field.read(cx).text.trim();
        is_link_input(link) || is_anchor_input(link) || self.keeps_file_link(link) || crate::external_link::link_input(link).is_some()
    }

    fn anchor_heading(&self, link: &str) -> Option<(BlockId, String, String)> {
        let id = crate::markdown::find_heading(&self.core.doc, link)?;
        crate::markdown::heading_anchors(&self.core.doc).into_iter().find(|h| h.0 == id)
    }

    fn anchor_candidates(&self, cx: &App) -> Vec<(BlockId, u8, String, String)> {
        let t = self.link_field.read(cx).text.trim().to_string();
        let Some(q) = t.strip_prefix('#') else { return vec![] };
        let q = q.to_lowercase();
        let level = |id: BlockId| match self.core.block(id).map(|b| &b.kind) { Some(BlockKind::Heading { level, .. }) => *level, _ => 1 };
        crate::markdown::heading_anchors(&self.core.doc).into_iter()
            .filter(|(_, text, slug)| !text.is_empty() && (text.to_lowercase().contains(&q) || slug.contains(&q) || fdl_core::spell::matches(text, &q)))
            .take(8).map(|(id, text, slug)| (id, level(id), text, slug)).collect()
    }

    fn pick_anchor(&mut self, text: &str, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        let only_link = matches!(self.menu, Some(Menu::Link { only_link: true, .. }));
        if !only_link && self.link_text_field.read(cx).text.is_empty() {
            self.link_text_field.update(cx, |f, cx| f.set_text(text, cx));
        }
        self.link_field.update(cx, |f, cx| f.set_text(&format!("#{slug}"), cx));
        self.submit_link(window, cx);
    }

    fn keeps_file_link(&self, link: &str) -> bool {
        (link.starts_with("./") || link.starts_with("../") || link == self.link_ui.orig.1) && crate::store::file_link(link)
    }

    pub(super) fn submit_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Link { block, range, only_link }) = self.menu.clone() else { return };
        let link = self.link_field.read(cx).text.trim().to_string();
        let file = self.keeps_file_link(&link);
        let anchor = is_anchor_input(&link);
        let outside = (!is_link_input(&link) || crate::external_link::local_path(&link).is_some()).then(|| crate::external_link::link_input(&link)).flatten();
        if !is_link_input(&link) && !file && !anchor && outside.is_none() {
            return;
        }
        let heading = if anchor { self.anchor_heading(&link).or_else(|| self.anchor_candidates(cx).into_iter().next().map(|(id, _, t, s)| (id, t, s))) } else { None };
        let (orig_text, orig_link) = self.link_ui.orig.clone();
        let mut text = if only_link { orig_text.clone() } else { self.link_text_field.read(cx).text.clone() };
        if text.is_empty() {
            text = heading.as_ref().map_or_else(|| link.clone(), |h| h.1.clone());
        }
        self.close_link_panel(window, cx);
        let url = match (&heading, anchor) {
            (Some(h), _) => format!("#{}", h.2),
            (None, true) => link.clone(),
            _ if file => link.clone(),
            _ if outside.is_some() => outside.clone().unwrap_or_default(),
            _ => normalize(&link),
        };
        if text == orig_text && (link == orig_link || url == orig_link) {
            return;
        }
        if !file && !anchor && outside.is_none() && !contains_url(&url) {
            return self.toast(crate::settings::tr("请输入有效的链接", "Enter a valid link"), cx);
        }
        self.core.sel = Selection { anchor: Pos::new(block, range.start), head: Pos::new(block, range.end) };
        self.core.checkpoint(EditKind::Other);
        self.core.break_coalescing();
        let end = if text == orig_text {
            range.end
        } else {
            self.core.replace_in_block(block, range.clone(), &text);
            range.start + text.len()
        };
        if let Some(t) = self.core.text_mut(block) {
            t.update_marks(range.start..end, |m| m.link = Some(url.clone()));
        }
        self.core.break_coalescing();
        self.core.sel = Selection::caret(Pos::new(block, end));
        self.changed(window, cx);
    }

    fn pick_local_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu @ Menu::Link { only_link, .. }) = self.menu.clone() else { return };
        let picked = crate::devtools::take_pick();
        let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some(crate::settings::tr("链接", "Link").into()), extensions: None }));
        cx.spawn_in(window, async move |this, cx| {
            let paths = match prompt { Some(p) => p.await.ok().and_then(Result::ok).flatten(), None => picked };
            let Some(path) = paths.and_then(|p| p.into_iter().next()) else { return };
            let _ = this.update_in(cx, |e, window, cx| {
                e.menu = Some(menu);
                if !only_link && e.link_text_field.read(cx).text.is_empty() {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
                    e.link_text_field.update(cx, |f, cx| f.set_text(&name, cx));
                }
                e.link_field.update(cx, |f, cx| f.set_text(&crate::external_link::file_url(&path), cx));
                e.submit_link(window, cx);
            });
        }).detach();
    }

    pub(super) fn close_link_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.menu, Some(Menu::Link { .. })) {
            self.menu = None;
        }
        window.focus(&self.focus, cx);
        self.restart_blink(window, cx);
        cx.notify();
    }

    pub(super) fn link_panel(&self, block: BlockId, range: Range<usize>, only_link: bool, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (x, bottom) = {
            let cache = self.cache.borrow();
            let l = cache.get(&block)?;
            let p = l.position_for(range.start);
            let rects = l.rects_for(range.clone());
            let bottom = rects.last().map_or(p.y + l.line_height, |r| r.bottom());
            (p.x, bottom)
        };
        self.probed(super::overlays::Probe::Point(Pos::new(block, range.start)));
        let input = |id: &'static str, field: &Entity<TextField>| {
            let focused = field.read(cx).is_focused(window);
            Field::new(id).sized(FieldSize::Sm).focused(focused).w(px(280.)).child(field.clone())
        };
        let label = |t: &'static str| div().h(px(32.)).mr(px(8.)).flex().items_center().child(t);
        let ok = self.link_input_ok(cx);
        let candidates = self.anchor_candidates(cx);
        let button = Button::primary("link-ok").sized(ButtonSize::Sm).label(crate::settings::text("确认")).ml(px(16.)).min_w(px(72.)).disabled(!ok)
            .when(ok, |d| d.on_click(cx.listener(|e, _, window, cx| e.submit_link(window, cx))));
        let rows = if only_link {
            div().child(input("link-url-input", &self.link_field))
        } else {
            div()
                .flex()
                .child(div().flex().flex_col().gap(px(10.)).child(label(crate::settings::text("文本"))).child(label(crate::settings::text("链接"))))
                .child(div().flex().flex_col().gap(px(10.)).child(input("link-text-input", &self.link_text_field)).child(input("link-url-input", &self.link_field)))
        };
        let anchors = (!candidates.is_empty()).then(|| {
            let items = candidates.into_iter().enumerate().map(|(i, (_, level, text, slug))| {
                let glyph = if level <= 6 { format!("heading-{level}") } else { "heading".into() };
                let label = text.clone();
                MenuItem::new(SharedString::from(format!("link-anchor-{i}"))).editor_icon(glyph).label(label)
                    .on_click(cx.listener(move |e, _, window, cx| e.pick_anchor(&text, &slug, window, cx)))
            });
            div().px(px(4.)).pb(px(4.)).flex().flex_col()
                .child(MenuSeparator::new())
                .child(MenuLabel::new(crate::settings::tr("本文标题", "Headings in this document")))
                .children(items)
        });
        let pick = crate::external_link::opens_paths().then(|| div().px(px(16.)).pb(px(12.)).mt(px(-6.)).flex()
            .child(Button::ghost("link-pick").sized(ButtonSize::Sm).icon("folder").label(crate::settings::tr("本地文件…", "Local File…"))
                .tip_above(crate::settings::tr("选择文件或文件夹", "Choose a file or folder"), None)
                .on_click(cx.listener(|e, _, window, cx| e.pick_local_link(window, cx)))));
        let el = Popover::new("link-panel")
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().p(px(16.)).flex().items_end().child(rows).child(button))
            .children(pick)
            .children(anchors);
        Some(at(self.rel(point(x, bottom)), Anchor::TopLeft, el))
    }

    pub(super) fn link_under(&self, p: Point<Pixels>) -> Option<LinkRef> {
        let cache = self.cache.borrow();
        for (id, l) in cache.iter() {
            if !l.bounds.contains(&p) {
                continue;
            }
            let Some(t) = self.core.text_of(*id) else { continue };
            for (r, m) in t.spans() {
                if m.link.is_some() && l.rects_for(r.clone()).iter().any(|b| b.contains(&p)) {
                    return link_at(t, r.start).map(|(r, _)| (*id, r));
                }
            }
        }
        None
    }

    pub(super) fn tag_under(&self, p: Point<Pixels>) -> Option<(LinkRef, String)> {
        let cache = self.cache.borrow();
        for (id, l) in cache.iter() {
            if *id == TITLE || !l.bounds.contains(&p) || self.core.block(*id).is_some_and(|b| matches!(b.kind, crate::model::BlockKind::Code { .. })) { continue }
            let Some(t) = self.core.text_of(*id) else { continue };
            for (r, tag) in fdl_core::props::tag_spans(&t.text) {
                if t.spans().any(|(s, m)| s.start < r.end && r.start < s.end && (m.code || m.link.is_some())) { continue }
                if l.rects_for(r.clone()).iter().any(|b| b.contains(&p)) { return Some(((*id, r), tag.to_string())) }
            }
        }
        None
    }

    pub(super) fn link_hover(&mut self, p: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let target = p.and_then(|p| self.link_under(p)).filter(|(b, _)| *b != TITLE);
        let tag = if target.is_some() { None } else { p.and_then(|p| self.tag_under(p)).map(|(r, _)| r) };
        if target != self.link_ui.target || tag != self.link_ui.tag {
            self.link_ui.target = target;
            self.link_ui.tag = tag;
            cx.notify();
        }
        self.sync_card(cx);
    }

    fn sync_card(&mut self, cx: &mut Context<Self>) {
        let u = &mut self.link_ui;
        let busy = matches!(self.menu, Some(Menu::Link { .. })) || self.dragging;
        let want = if busy {
            None
        } else if u.over[0] || u.over[2] {
            u.card.clone()
        } else {
            u.target.clone()
        };
        if want == u.card {
            u.pending = None;
            return;
        }
        if u.pending.as_ref().is_some_and(|(w, _)| *w == want) {
            return;
        }
        let w = want.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CARD_DELAY).await;
            let _ = this.update(cx, |e, cx| {
                if e.link_ui.pending.as_ref().is_some_and(|(p, _)| *p == w) {
                    e.link_ui.pending = None;
                    e.set_card(w, cx);
                }
            });
        });
        u.pending = Some((want, task));
    }

    fn set_card(&mut self, card: Option<LinkRef>, cx: &mut Context<Self>) {
        let u = &mut self.link_ui;
        if card.is_some() {
            u.shown += 1;
        }
        u.card = card;
        u.more = false;
        u.over = [false; 3];
        cx.notify();
    }

    pub(super) fn hide_link_card(&mut self, cx: &mut Context<Self>) {
        self.link_ui.pending = None;
        if self.link_ui.card.is_some() {
            self.set_card(None, cx);
        }
    }

    fn card_over(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        self.link_ui.over[i] = on;
        if i > 0 {
            if on {
                self.link_ui.more_task = None;
                if !self.link_ui.more {
                    self.link_ui.more = true;
                    cx.notify();
                }
            } else if !self.link_ui.over[1] && !self.link_ui.over[2] {
                self.link_ui.more_task = Some(cx.spawn(async |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let _ = this.update(cx, |e, cx| {
                        if !e.link_ui.over[1] && !e.link_ui.over[2] {
                            e.link_ui.more = false;
                            cx.notify();
                        }
                    });
                }));
            }
        }
        self.sync_card(cx);
    }

    fn remove_link(&mut self, (block, range): LinkRef, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_link_card(cx);
        self.core.checkpoint(EditKind::Other);
        if let Some(t) = self.core.text_mut(block) {
            t.update_marks(range, |m| m.link = None);
        }
        self.core.break_coalescing();
        self.changed(window, cx);
    }

    fn link_url(&self, (block, range): &LinkRef) -> Option<String> {
        self.core.text_of(*block).and_then(|t| link_at(t, range.start)).map(|(_, l)| l)
    }

    pub(super) fn link_card(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lr = self.link_ui.card.clone()?;
        if self.menu.is_some() {
            return None;
        }
        let url = self.link_url(&lr)?;
        let rects = self.cache.borrow().get(&lr.0)?.rects_for(lr.1.clone());
        let first = *rects.first()?;
        let union = rects.iter().skip(1).fold(first, |a, b| a.union(b));
        let view_top = self.list.viewport_bounds().top();
        let x = union.center().x - px(CARD_W / 2.);
        let above = first.top() - px(7. + CARD_H) >= view_top;
        let (pos, corner) = if above { (point(x, first.top() - px(7.)), Anchor::BottomLeft) } else { (point(x, union.bottom() + px(7.)), Anchor::TopLeft) };
        let btn = |id: &'static str, ic: &'static str, on: bool| {
            Button::ghost(id).sized(ButtonSize::Xs).ml(px(8.)).selected(on).when(on, |d| d.bg(color::accent()))
                .child(icon(ic, 18., if on { color::foreground() } else { color::muted_foreground() }))
        };
        let edit = lr.clone();
        let remove = lr.clone();
        let more = self.link_ui.more;
        let submenu = more.then(|| {
            let u = url.clone();
            let here = crate::external_link::local_path(&url).filter(|_| crate::local_folders::can_reveal());
            Popover::new("link-card-more")
                .menu()
                .absolute()
                .left(px(CARD_MORE_X - 9.))
                .top(px(8. + 24. + 2.))
                .w(px(SUBMENU_W))
                .on_hover(cx.listener(|e, h: &bool, _, cx| e.card_over(2, *h, cx)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(menu_item("lc-copy", "globe", crate::settings::text("复制原始网页链接")).on_click(cx.listener(move |e, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(u.clone()));
                    e.link_ui.more = false;
                    e.toast_kind(ToastKind::Success, crate::settings::text("链接已复制到剪贴板"), cx);
                })))
                .when_some(here, |m, p| m.child(menu_item("lc-reveal", "folder", crate::local_folders::show_in_files()).on_click(cx.listener(move |e, _, _, cx| {
                    e.link_ui.more = false;
                    if !p.exists() { e.toast_kind(ToastKind::Error, crate::settings::tr("文件已移走或删除", "The file was moved or deleted"), cx) }
                    else if crate::devtools::scripted() { eprintln!("devtools: reveal {}", p.display()) } else { cx.reveal_path(&p) }
                    cx.notify();
                }))))
        });
        let el = Popover::new("link-card")
            .relative()
            .h(px(CARD_H))
            .w(px(CARD_W))
            .p(px(8.))
            .flex()
            .items_center()
            .on_hover(cx.listener(|e, h: &bool, _, cx| e.card_over(0, *h, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(184.))
                    .h(px(24.))
                    .flex_none()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .child(div().ml(px(4.)).pr(px(4.)).flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(color::muted_foreground()).child(crate::editor_ui::ui_text(crate::external_link::shown(&url)))),
            )
            .child(
                btn("lc-edit", "pen-line", false)
                    .tip_above(crate::settings::text("编辑链接"), None)
                    .on_click(cx.listener(move |e, _, window, cx| {
                        let (b, r) = edit.clone();
                        e.open_link_panel(b, r, false, window, cx);
                    })),
            )
            .child(
                btn("lc-remove", "unlink", false)
                    .tip_above(crate::settings::text("移除链接"), None)
                    .on_click(cx.listener(move |e, _, window, cx| e.remove_link(remove.clone(), window, cx))),
            )
            .child(Separator::new().vertical().ml(px(8.)).h(px(18.)))
            .child(
                btn("lc-more", "layout-grid", more)
                    .on_hover(cx.listener(|e, h: &bool, _, cx| e.card_over(1, *h, cx)))
                    .on_click(cx.listener(|e, _, _, cx| {
                        e.link_ui.more = true;
                        cx.notify();
                    })),
            )
            .children(submenu)
            .with_animation(("link-card-fade", self.link_ui.shown), Animation::new(Duration::from_millis(150)), |el, k| el.opacity(k));
        let _ = window;
        Some(at(self.rel(pos), corner, el))
    }

    pub(super) fn link_press(&mut self, p: Pos) {
        self.link_ui.click = self.core.text_of(p.block).and_then(|t| link_at(t, p.offset)).map(|(_, l)| l);
    }

    pub(super) fn tag_press(&mut self, tag: String) { self.link_ui.click = Some(format!("{TAG_CLICK}{tag}")); }

    pub(super) fn link_release(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.link_ui.click.take()
            && self.core.sel.is_collapsed()
        {
            if let Some(tag) = url.strip_prefix(TAG_CLICK) {
                cx.emit(super::view::EditorEvent::Search(format!("tag:{tag}")));
            } else if url.starts_with('#') {
                match crate::markdown::find_heading(&self.core.doc, &url) {
                    Some(id) => self.go_to_heading(id, cx),
                    None => self.toast(crate::settings::tr("找不到这个标题", "Heading not found"), cx),
                }
            } else if url.starts_with("ohmynote-wiki:") || crate::paste::relative_link(&url) && !url.starts_with("www.") {
                cx.emit(super::view::EditorEvent::OpenRelative(url));
            } else if !follow(cx, &url) { self.toast_kind(ToastKind::Info, not_opened(), cx); }
        }
    }

    pub(super) fn pointer_rects(&self) -> Vec<Bounds<Pixels>> {
        let Some((b, r)) = self.link_ui.target.as_ref().or(self.link_ui.tag.as_ref()) else { return vec![] };
        self.cache.borrow().get(b).map(|l| l.rects_for(r.clone())).unwrap_or_default()
    }

    pub(super) fn tb_drop_over(&mut self, m: Menu, i: usize, on: bool, _cx: &mut Context<Self>) {
        self.link_ui.tb_task = None;
        if self.menu.as_ref() != Some(&m) { return; }
        self.link_ui.tb_over.retain(|value| *value != i);
        if on { self.link_ui.tb_over.push(i); }
    }

    fn query_from_selection(&self) -> String {
        if self.core.in_block_mode() {
            self.core.copied().map(|(t, _)| t).unwrap_or_default()
        } else {
            self.core.selected_text()
        }
    }

    pub(super) fn search_selection(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        let q = self.query_from_selection();
        cx.emit(super::view::EditorEvent::Search(q));
    }

    pub(super) fn web_search_selection(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        let q = self.query_from_selection();
        open(cx, &web_search_url(&q));
        cx.notify();
    }

    pub(super) fn tb_more_menu(&self, folded: &[Tool], block: BlockId, room: f32, cx: &Context<Self>) -> Popover {
        let mark = |id: &'static str, ic: &'static str, label: &'static str, keys: &'static str, mark: Mark, get: fn(&Marks) -> bool| {
            row(id, ic, label, false, false).checked(self.mark_active(get)).shortcut(keys)
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| { cx.stop_propagation(); e.menu = None; e.toggle_mark(mark, window, cx); }))
        };
        let mut rows: Vec<MenuItem> = vec![];
        let mut actions: Vec<MenuItem> = vec![];
        for t in folded {
            match t {
                Tool::Align => rows.extend(self.align_rows(block).into_iter().map(|a| self.align_row(a, cx))),
                Tool::Bold => rows.push(mark("tm-b", "bold", text("粗体"), hint("editor::Bold", "⌘ + B"), Mark::Bold, |m| m.bold)),
                Tool::Strike => rows.push(mark("tm-s", "strikethrough", text("删除线"), hint("editor::Strike", "⌘ + Shift + X"), Mark::Strike, |m| m.strike)),
                Tool::Italic => rows.push(mark("tm-i", "italic", text("斜体"), hint("editor::Italic", "⌘ + I"), Mark::Italic, |m| m.italic)),
                Tool::Underline => rows.push(mark("tm-u", "underline", text("下划线"), hint("editor::Underline", "⌘ + U"), Mark::Underline, |m| m.underline)),
                Tool::Code => rows.push(mark("tm-code", "code", text("代码"), hint("editor::InlineCode", "⌘ + Control + C"), Mark::Code, |m| m.code)),
                Tool::Link => rows.push(row("tm-link", "link", text("链接"), false, false).shortcut(hint("editor::Link", "⌘ + K"))
                    .on_mouse_down(MouseButton::Left, cx.listener(|e, _, window, cx| { cx.stop_propagation(); e.menu = None; e.link_from_selection(window, cx); }))),
                Tool::Equation => rows.push(row("tm-equation", "sigma", text("转为公式"), false, false)
                    .on_mouse_down(MouseButton::Left, cx.listener(|e, _, window, cx| { cx.stop_propagation(); e.menu = None; e.selection_to_equation(window, cx); }))),
                Tool::Comment => rows.push(row("tm-comment", "comment", text("评论"), false, false).shortcut(hint("editor::AddComment", "⌘ + Option + M"))
                    .on_mouse_down(MouseButton::Left, cx.listener(|e, _, window, cx| { cx.stop_propagation(); e.menu = None; e.start_comment(window, cx); }))),
                Tool::Search => actions.push(row("tm-search", "search", text("文档库内搜索"), false, false)
                    .on_mouse_down(MouseButton::Left, cx.listener(|e, _, _, cx| { cx.stop_propagation(); e.search_selection(cx); }))),
                Tool::WebSearch => actions.push(row("tm-web", "globe", text("网页搜索"), false, false)
                    .on_mouse_down(MouseButton::Left, cx.listener(|e, _, _, cx| { cx.stop_propagation(); e.web_search_selection(cx); }))),
                Tool::Turn | Tool::Color | Tool::More | Tool::Rule => {}
            }
        }
        let has_sep = !rows.is_empty() && !actions.is_empty();
        Popover::new("tb-more-menu")
            .menu()
            .w(px(if rows.is_empty() { SUBMENU_W } else { crate::design::menu_w::MD }))
            .fit(room)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|e, h: &bool, _, cx| e.tb_drop_over(Menu::TbMore, 1, *h, cx)))
            .children(rows)
            .when(has_sep, |d| d.child(MenuSeparator::new()))
            .children(actions)
    }
}

fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn web_search_url(s: &str) -> String {
    let base = match crate::settings::prefs().search_engine.as_str() {
        "bing" => "https://www.bing.com/search?q=",
        "baidu" => "https://www.baidu.com/s?wd=",
        "duckduckgo" => "https://duckduckgo.com/?q=",
        _ => "https://www.google.com/search?q=",
    };
    format!("{base}{}", encode_query(s))
}

fn menu_item(id: &'static str, ic: &'static str, label: &'static str) -> MenuItem {
    MenuItem::new(id).icon(ic).label(label)
}

use crate::input::TextField;

#[cfg(test)]
mod tests {
    use super::{contains_url, is_link_input, link_at, normalize, openable};
    use crate::model::{Marks, RichText};

    #[test]
    fn input_rule() {
        for ok in ["example.com", "https://example.com/a?b=c#d", "www.baidu.com", "localhost:8080", "http://127.0.0.1/x", "a@b.com", "mailto:a@b.cn", "ftp://host", "git://x"] {
            assert!(is_link_input(ok), "{ok}");
        }
        for bad in ["", "hello", "hello world", "一个链接", "data:a@b.com", "http://"] {
            assert!(!is_link_input(bad), "{bad}");
        }
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize("example.com"), "http://example.com");
        assert_eq!(normalize("HTTPS://x.cn"), "HTTPS://x.cn");
        assert_eq!(normalize("a@b.com"), "mailto:a@b.com");
        assert_eq!(normalize("svn://repo"), "svn://repo");
        assert!(contains_url("http://example.com"));
        assert!(contains_url("http://a.io"));
        assert!(!contains_url("hello"));
    }

    #[test]
    fn opens_only_web_and_mail_schemes() {
        for ok in ["https://example.com/a?b", "HTTP://X.CN", "mailto:a@b.cn", "vscode://file/x", "VSCode:x"] { assert!(openable(ok), "{ok}"); }
        for scheme in ["ftp", "sftp", "ftps", "nfs", "svn", "git"] { let u = format!("{scheme}://host/x"); assert!(is_link_input(&u) && !openable(&u), "{u}"); }
        for bad in ["javascript:alert(1)", "JavaScript:x", "file:///etc/passwd", "FILE:/Applications/Calculator.app", "data:text/html,x", "x-apple.systempreferences:", "smb://host/share",
            " https://x", "https://x\n-a", "https://x\u{7f}", "https://x\u{0}", "/etc/passwd", "\\\\host\\share"] {
            assert!(!openable(bad), "{bad:?}");
        }
        assert!(normalize("javascript:alert(1)").starts_with("http://"));
        assert!(normalize("file:///etc/passwd").starts_with("http://"));
    }

    #[test]
    fn link_ranges() {
        let mut t = RichText::default();
        t.push("ab", Marks::default());
        t.push("cd", Marks { link: Some("u".into()), ..Default::default() });
        t.push("ef", Marks { link: Some("u".into()), bold: true, ..Default::default() });
        t.push("g", Marks::default());
        assert_eq!(link_at(&t, 3), Some((2..6, "u".into())));
        assert_eq!(link_at(&t, 5), Some((2..6, "u".into())));
        assert_eq!(link_at(&t, 1), None);
        assert_eq!(link_at(&t, 6), None);
    }
}
