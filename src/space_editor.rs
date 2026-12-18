use crate::app::Workspace;
use crate::design::{
    Align, Button, ButtonSize, Field, FieldSize, Label, Pointer, Popover, ScrollBar, Segment, Segmented, Separator,
    Slider, Swatch, color, geo, hang, menu, room,
};
use crate::editor::emoji::{self, Emoji};
use crate::editor_ui;
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{text, tr};
use crate::theme;
use crate::themes::space_theme::{PalettePage, SPACE_SYMBOLS, SpaceAppearance, parse_hex, resolved_space_symbol};
use crate::ui::{TipExt, icon};
use gpui::{prelude::FluentBuilder, *};
use std::rc::Rc;

const EDITOR_W: f32 = 328.;
const EDITOR_EST_H: f32 = 560.;
const ICON_COLS: usize = 8;
const EMOJI_COLS: usize = 8;
const EMOJI_CELL: f32 = 33.;
const EMOJI_GAP: f32 = 2.;
const EMOJI_ROW_H: f32 = 34.;
const EMOJI_TITLE_H: f32 = 22.;
const EMOJI_RESULTS_TOP: f32 = 4.;
const EMOJI_SCROLL_H: f32 = 132.;

const EMOJI_NAV: [(&str, &str); 8] = [
    ("最近", "emoji-frequent"),
    ("表情符号", "emoji-people"),
    ("动物", "emoji-nature"),
    ("食物", "emoji-foods"),
    ("活动", "emoji-activity"),
    ("地点", "emoji-places"),
    ("物件", "emoji-objects"),
    ("符号", "emoji-symbols"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceIconTab {
    Emoji,
    Icons,
}

pub(crate) struct SpaceEditorState {
    pub key: String,
    pub bounds: Bounds<Pixels>,
    pub page: usize,
    pub tab: SpaceIconTab,
    pub live_intensity: Option<f32>,
    pub field: Entity<TextField>,
    pub _sub: Subscription,
    pub emoji_field: Entity<TextField>,
    pub _emoji_sub: Subscription,
    pub emoji_scroll: ScrollHandle,
    pub emoji_bar: Rc<ScrollBar>,
}

struct EmojiSection {
    title: &'static str,
    emojis: Vec<&'static Emoji>,
    top: f32,
    title_h: f32,
}

impl EmojiSection {
    fn height(&self) -> f32 {
        self.title_h + self.emojis.len().div_ceil(EMOJI_COLS) as f32 * EMOJI_ROW_H
    }
}

fn emoji_sections(query: &str) -> Vec<EmojiSection> {
    let groups: Vec<(&'static str, Vec<&'static Emoji>, f32)> = if query.is_empty() {
        let mut g = vec![("最近", emoji::frequent(), EMOJI_TITLE_H)];
        for (i, &t) in emoji::CATEGORIES.iter().enumerate() {
            g.push((t, emoji::category(i).collect(), EMOJI_TITLE_H));
        }
        g
    } else {
        vec![("", emoji::search(query), EMOJI_RESULTS_TOP)]
    };
    let mut top = 0.;
    groups
        .into_iter()
        .map(|(title, emojis, title_h)| {
            let s = EmojiSection { title, emojis, top, title_h };
            top += s.height();
            s
        })
        .collect()
}

pub fn apply_space_symbol(meta: &mut fdl_core::top_folders::SpaceMeta, sym: &str) {
    let s = sym.trim();
    meta.space_symbol = (!s.is_empty()).then(|| s.to_string());
    meta.space_icon = None;
}

pub fn apply_space_emoji(meta: &mut fdl_core::top_folders::SpaceMeta, ch: &str) {
    let e = ch.trim();
    if e.is_empty() {
        return;
    }
    meta.space_icon = Some(e.to_string());
    meta.space_symbol = None;
}

pub fn clear_space_icon(meta: &mut fdl_core::top_folders::SpaceMeta) {
    meta.space_icon = None;
    meta.space_symbol = None;
}

pub fn has_custom_space_icon(meta: &fdl_core::top_folders::SpaceMeta) -> bool {
    meta.space_icon.as_deref().is_some_and(|s| !s.trim().is_empty())
        || meta.space_symbol.as_deref().is_some_and(|s| {
            let t = s.trim();
            !t.is_empty() && t != "folder"
        })
}

pub fn palette_page_for_spec(spec: Option<&str>) -> usize {
    let Some(spec) = spec.map(str::trim) else { return 0 };
    if let Some((group, _)) = spec.split_once('-') {
        return match group {
            "brand" => 0,
            "pair" | "pairs" => 1,
            "pastel" => 2,
            "drab" | "muted" => 3,
            "grey" | "gray" | "greyscale" | "neutral" => 4,
            _ => 0,
        };
    }
    0
}

fn section_title(t: &'static str, h: f32) -> Div {
    div()
        .w_full()
        .h(px(h))
        .flex()
        .items_center()
        .text_size(px(11.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color::muted_foreground())
        .child(text(t))
}

impl Workspace {
    pub(crate) fn open_space_editor(&mut self, key: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.folder_drag.fav_menu = None;
        self.folder_drag.space_switcher = None;
        emoji::detect(window);
        let meta = self.store.space_meta(key).unwrap_or_default();
        let initial = meta.space_name.clone().unwrap_or_else(|| {
            self.store
                .top_spaces()
                .into_iter()
                .find(|s| s.0 == key)
                .map(|s| s.1)
                .unwrap_or_default()
        });
        let page = palette_page_for_spec(meta.space_color.as_deref());
        let tab = if meta.space_icon.as_deref().is_some_and(|s| !s.trim().is_empty()) {
            SpaceIconTab::Emoji
        } else {
            SpaceIconTab::Icons
        };
        let field = cx.new(|cx| {
            let mut f = TextField::new("空间名称", cx);
            f.placeholder_color = color::placeholder();
            f.set_text(&initial, cx);
            f
        });
        let k = key.to_string();
        let sub = cx.subscribe(&field, move |w: &mut Workspace, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Changed => {
                let text = f.read(cx).text.trim().to_string();
                let _ = w.store.update_space_meta(&k, |m| {
                    m.space_name = (!text.is_empty()).then_some(text);
                });
                cx.refresh_windows();
                cx.notify();
            }
            TextFieldEvent::Submit | TextFieldEvent::Cancel => {
                w.folder_drag.space_editor = None;
                cx.notify();
            }
            _ => {}
        });
        let emoji_field = cx.new(|cx| {
            let mut f = TextField::new("搜索", cx);
            f.size = 12.5;
            f.line_height = 18.;
            f.placeholder_color = color::placeholder();
            f
        });
        let k_em = key.to_string();
        let emoji_sub = cx.subscribe(&emoji_field, move |w: &mut Workspace, f, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Changed => {
                if let Some(ed) = w.folder_drag.space_editor.as_ref() {
                    ed.emoji_scroll.set_offset(Point::default());
                }
                cx.notify();
            }
            TextFieldEvent::Submit => {
                let q = f.read(cx).query().trim().to_string();
                if let Some(e) = (!q.is_empty()).then(|| emoji::search(&q).into_iter().next()).flatten() {
                    emoji::add_frequent(e.id);
                    let _ = w.store.update_space_meta(&k_em, |m| apply_space_emoji(m, e.char));
                    cx.refresh_windows();
                    cx.notify();
                }
            }
            TextFieldEvent::Cancel => {
                if !f.read(cx).text.is_empty() {
                    f.update(cx, |f, cx| f.set_text("", cx));
                    if let Some(ed) = w.folder_drag.space_editor.as_ref() {
                        ed.emoji_scroll.set_offset(Point::default());
                    }
                } else {
                    w.folder_drag.space_editor = None;
                }
                cx.notify();
            }
            _ => {}
        });
        let handle = field.read(cx).focus_handle(cx);
        self.folder_drag.space_editor = Some(SpaceEditorState {
            key: key.to_string(),
            bounds,
            page,
            tab,
            live_intensity: None,
            field,
            _sub: sub,
            emoji_field,
            _emoji_sub: emoji_sub,
            emoji_scroll: ScrollHandle::new(),
            emoji_bar: Rc::new(ScrollBar::rounded(6.)),
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(crate) fn render_space_editor(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = self.folder_drag.space_editor.as_ref()?;
        let spaces = self.visible_spaces();
        let (_, key, _, meta) = spaces.into_iter().find(|s| s.1 == ed.key)?;
        let look = self.space_look_on(&meta, theme::dark());
        let tinted = crate::themes::space_theme::is_tinted(meta.space_color.as_deref(), ed.live_intensity.or(meta.space_intensity));
        let page_idx = ed.page.min(PalettePage::ALL.len() - 1);
        let page = PalettePage::ALL[page_idx];
        let cur_emoji = meta.space_icon.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let cur_symbol = resolved_space_symbol(meta.space_symbol.as_deref());
        let cur_color = meta.space_color.as_deref();
        let intensity = ed.live_intensity.or(meta.space_intensity).unwrap_or(0.7).clamp(0.0, 1.0);
        let appearance = SpaceAppearance::parse(meta.space_appearance.as_deref().unwrap_or("auto"));
        let field = ed.field.clone();
        let focused = field.read(cx).focus_handle(cx).is_focused(window);
        let g = geo();
        let grow = (theme::ui_font() - 13.).max(0.);
        let editor_w = EDITOR_W + grow * 18.;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(Label::new(tr("编辑空间", "Edit Space")))
            .child(
                Button::ghost("space-ed-close")
                    .sized(ButtonSize::Xs)
                    .icon("x")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.folder_drag.space_editor = None;
                        cx.notify();
                    })),
            );

        let badge_bg = if tinted { look.badge_bg } else { color::muted() };
        let badge_fg = if tinted { look.badge_fg } else { color::foreground() };
        let badge_rim = if tinted { look.accent.opacity(0.35) } else { color::border() };
        let pick_bg = if tinted { look.badge_bg } else { color::muted() };
        let pick_rim = if tinted { look.accent.opacity(0.6) } else { color::ring() };
        let preview_badge = div()
            .id("space-ed-icon-preview")
            .size(px(22.))
            .flex_none()
            .rounded(px(6.))
            .bg(badge_bg)
            .border_1()
            .border_color(badge_rim)
            .flex()
            .items_center()
            .justify_center()
            .cursor_control()
            .child(match cur_emoji {
                Some(em) => div().text_size(px(14.)).line_height(px(17.)).child(em.to_string()).into_any_element(),
                None => icon(cur_symbol, 14., badge_fg).into_any_element(),
            })
            .on_click(cx.listener(|w, _, window, cx| {
                if let Some(ed) = w.folder_drag.space_editor.as_mut() {
                    ed.tab = match ed.tab {
                        SpaceIconTab::Icons => SpaceIconTab::Emoji,
                        SpaceIconTab::Emoji => SpaceIconTab::Icons,
                    };
                    if ed.tab == SpaceIconTab::Emoji {
                        let fh = ed.emoji_field.read(cx).focus_handle(cx);
                        window.focus(&fh, cx);
                    }
                }
                cx.notify();
            }));

        let name_section = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_size(px(g.text_xs)).text_color(color::muted_foreground()).child(tr("名称", "Name")))
            .child(
                Field::new("space-ed-name")
                    .sized(FieldSize::Sm)
                    .pl(px(5.))
                    .focused(focused)
                    .child(preview_badge)
                    .child(div().w(px(1.)).h(px(14.)).flex_none().bg(color::border()))
                    .child(div().flex_1().min_w_0().child(field)),
            );

        let tab_btn = |id: &'static str, label: &'static str, target: SpaceIconTab| {
            let active = ed.tab == target;
            div()
                .id(id)
                .relative()
                .pb(px(6.))
                .cursor_control()
                .text_size(px(g.text_xs))
                .line_height(px(18.))
                .whitespace_nowrap()
                .when(active, |d| d.text_color(color::foreground()).font_weight(FontWeight::MEDIUM))
                .when(!active, |d| d.text_color(color::muted_foreground()).hover(|s| s.text_color(color::foreground())))
                .children(crate::devtools::anchor_probe(id))
                .child(label)
                .when(active, |d| {
                    d.child(div().absolute().left_0().right_0().bottom(px(-1.)).h(px(2.)).rounded(px(1.)).bg(color::foreground()))
                })
                .on_click(cx.listener(move |w, _, window, cx| {
                    if let Some(ed) = w.folder_drag.space_editor.as_mut() {
                        ed.tab = target;
                        if target == SpaceIconTab::Emoji {
                            let fh = ed.emoji_field.read(cx).focus_handle(cx);
                            window.focus(&fh, cx);
                        }
                    }
                    cx.notify();
                }))
        };

        let can_remove = has_custom_space_icon(&meta);
        let k_rm = key.clone();
        let remove_btn = Button::ghost("space-icon-remove")
            .sized(ButtonSize::Xs)
            .disabled(!can_remove)
            .relative()
            .text_color(color::muted_foreground())
            .label(tr("移除", "Remove"))
            .children(crate::devtools::anchor_probe("space-icon-remove"))
            .on_click(cx.listener(move |w, _, _, cx| {
                let _ = w.store.update_space_meta(&k_rm, clear_space_icon);
                cx.refresh_windows();
                cx.notify();
            }));

        let picker_tabs = div()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color::border())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(tab_btn("space-tab-emoji", tr("表情符号", "Emoji"), SpaceIconTab::Emoji))
                    .child(tab_btn("space-tab-icons", tr("图标", "Icons"), SpaceIconTab::Icons)),
            )
            .child(div().pb(px(3.)).child(remove_btn));

        let picker_body: AnyElement = match ed.tab {
            SpaceIconTab::Icons => {
                let mut sym_grid = div().flex().flex_col().gap(px(4.)).pt(px(2.));
                for row in SPACE_SYMBOLS.chunks(ICON_COLS) {
                    let mut line = div().flex().items_center().justify_between().gap(px(2.));
                    for &sym in row {
                        let picked = cur_emoji.is_none() && cur_symbol == sym;
                        let k_sym = key.clone();
                        let sym_s = sym.to_string();
                        let fg = if picked { badge_fg } else { color::foreground().opacity(0.8) };
                        line = line.child(
                            div()
                                .id(SharedString::from(format!("space-sym-{sym}")))
                                .relative()
                                .size(px(32.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_control()
                                .when(picked, |d| d.bg(pick_bg).border_1().border_color(pick_rim))
                                .when(!picked, |d| d.hover(|s| s.bg(color::accent_hover())))
                                .children(crate::devtools::anchor_probe(format!("space-sym-{sym}")))
                                .child(icon(sym, 16., fg))
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    let _ = w.store.update_space_meta(&k_sym, |m| apply_space_symbol(m, &sym_s));
                                    cx.refresh_windows();
                                    cx.notify();
                                })),
                        );
                    }
                    sym_grid = sym_grid.child(line);
                }
                sym_grid.into_any_element()
            }
            SpaceIconTab::Emoji => {
                let em_field = ed.emoji_field.clone();
                let em_focused = em_field.read(cx).focus_handle(cx).is_focused(window);
                let em_has_text = !em_field.read(cx).text.is_empty();
                let q = em_field.read(cx).query().trim().to_string();
                let searching = !q.is_empty();
                let secs = emoji_sections(&q);
                let content_h = secs.last().map_or(0., |s| s.top + s.height());
                let off = (-f32::from(ed.emoji_scroll.offset().y)).clamp(0., (content_h - EMOJI_SCROLL_H).max(0.));
                let current = secs.iter().rposition(|s| s.top <= off + 0.5).unwrap_or(0);

                let search_field = Field::new("space-emoji-search")
                    .sized(FieldSize::Sm)
                    .h(px(28.))
                    .pl(px(8.))
                    .pr(px(if em_has_text { 26. } else { 8. }))
                    .focused(em_focused)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .children(crate::devtools::anchor_probe("space-emoji-search"))
                    .child(icon("search", 13., color::muted_foreground()))
                    .child(div().flex_1().min_w_0().child(em_field))
                    .when(em_has_text, |d| {
                        d.child(
                            Button::ghost("space-emoji-search-clear")
                                .sized(ButtonSize::Xs)
                                .icon("x")
                                .absolute()
                                .right(px(2.))
                                .top(px(2.))
                                .on_click(cx.listener(|w, _, window, cx| {
                                    if let Some(ed) = w.folder_drag.space_editor.as_ref() {
                                        ed.emoji_field.update(cx, |f, cx| f.set_text("", cx));
                                        ed.emoji_scroll.set_offset(Point::default());
                                        let fh = ed.emoji_field.read(cx).focus_handle(cx);
                                        window.focus(&fh, cx);
                                    }
                                    cx.notify();
                                })),
                        )
                    });

                let k_rand = key.clone();
                let random_btn = Button::outline("space-emoji-random")
                    .sized(ButtonSize::Tool)
                    .relative()
                    .tip(tr("随机", "Random"), None)
                    .children(crate::devtools::anchor_probe("space-emoji-random"))
                    .child(editor_ui::icon("shuffle", 14., color::muted_foreground()))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        let e = emoji::random_pick();
                        let _ = w.store.update_space_meta(&k_rand, |m| apply_space_emoji(m, e.char));
                        cx.refresh_windows();
                        cx.notify();
                    }));

                let search_row = div().flex().items_center().gap(px(6.)).child(search_field).child(random_btn);

                let scroll_view: AnyElement = if searching && secs.first().is_none_or(|s| s.emojis.is_empty()) {
                    div()
                        .h(px(EMOJI_SCROLL_H))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(g.text_xs))
                        .text_color(color::muted_foreground())
                        .child(tr("无匹配结果", "No matches"))
                        .into_any_element()
                } else {
                    let mut content = div().relative().w_full().h(px(content_h));
                    for (si, s) in secs.iter().enumerate() {
                        if s.top > off + EMOJI_SCROLL_H || s.top + s.height() < off {
                            continue;
                        }
                        if !searching && si != current {
                            content = content.child(section_title(s.title, s.title_h).absolute().top(px(s.top)).left_0());
                        }
                        for (ri, row) in s.emojis.chunks(EMOJI_COLS).enumerate() {
                            let y = s.top + s.title_h + ri as f32 * EMOJI_ROW_H;
                            if y > off + EMOJI_SCROLL_H || y + EMOJI_ROW_H < off {
                                continue;
                            }
                            let mut line = div().absolute().top(px(y)).left_0().flex().gap(px(EMOJI_GAP));
                            for (ci, &e) in row.iter().enumerate() {
                                let i = ri * EMOJI_COLS + ci;
                                let picked = cur_emoji == Some(e.char);
                                let k_em = key.clone();
                                line = line.child(
                                    div()
                                        .id(("space-em", si * 10_000 + i))
                                        .relative()
                                        .w(px(EMOJI_CELL))
                                        .h(px(EMOJI_CELL))
                                        .rounded(px(7.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_control()
                                        .text_size(px(20.))
                                        .line_height(px(EMOJI_CELL))
                                        .when(picked, |d| d.bg(pick_bg).border_1().border_color(pick_rim))
                                        .when(!picked, |d| d.hover(|s| s.bg(color::accent_hover())))
                                        .tip(e.name, None)
                                        .children(crate::devtools::anchor_probe(format!("space-emoji-{}", e.id)))
                                        .child(e.char)
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            emoji::add_frequent(e.id);
                                            let _ = w.store.update_space_meta(&k_em, |m| apply_space_emoji(m, e.char));
                                            cx.refresh_windows();
                                            cx.notify();
                                        })),
                                );
                            }
                            content = content.child(line);
                        }
                    }
                    let sticky = (!searching).then(|| {
                        let s = &secs[current];
                        let next = secs.get(current + 1).map_or(f32::INFINITY, |n| n.top);
                        let y = (next - off - EMOJI_TITLE_H).min(0.);
                        section_title(s.title, EMOJI_TITLE_H)
                            .absolute()
                            .top(px(y))
                            .left_0()
                            .bg(color::popover().opacity(0.92))
                    });
                    let thumb = ed.emoji_bar.render(&ed.emoji_scroll);
                    div()
                        .id("space-emoji-scroll-area")
                        .relative()
                        .h(px(EMOJI_SCROLL_H))
                        .overflow_hidden()
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .child(
                            div()
                                .id("space-emoji-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&ed.emoji_scroll)
                                .child(content),
                        )
                        .children(sticky)
                        .child(thumb)
                        .into_any_element()
                };

                let mut nav = div()
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(color::border())
                    .flex()
                    .items_center()
                    .justify_between();
                for (i, &(label, ic)) in EMOJI_NAV.iter().enumerate() {
                    let on = !searching && i == current;
                    nav = nav.child(
                        Button::ghost(("space-emoji-nav", i))
                            .sized(ButtonSize::Xs)
                            .selected(on)
                            .tip(text(label), None)
                            .child(editor_ui::icon(ic, 14., if on { color::foreground() } else { color::muted_foreground() }))
                            .on_click(cx.listener(move |w, _, _, cx| {
                                if let Some(ed) = w.folder_drag.space_editor.as_ref() {
                                    ed.emoji_field.update(cx, |f, cx| f.set_text("", cx));
                                    let top = emoji_sections("").get(i).map_or(0., |s| s.top);
                                    ed.emoji_scroll.set_offset(point(px(0.), px(-top)));
                                }
                                cx.notify();
                            })),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pt(px(2.))
                    .child(search_row)
                    .child(scroll_view)
                    .child(nav)
                    .into_any_element()
            }
        };

        let icon_picker_section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(picker_tabs)
            .child(picker_body);

        let mut page_tabs = div().flex().items_center().gap(px(2.));
        for (pi, p) in PalettePage::ALL.iter().enumerate() {
            let sel = pi == page_idx;
            page_tabs = page_tabs.child(
                div()
                    .id(SharedString::from(format!("space-pal-{}", p.id())))
                    .flex_1()
                    .h(px(22. + grow * 2.))
                    .px(px(4.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_control()
                    .text_size(px((g.text_xs - 1.).max(10.5)))
                    .whitespace_nowrap()
                    .when(sel, |d| d.bg(color::muted()).text_color(color::foreground()).font_weight(FontWeight::MEDIUM))
                    .when(!sel, |d| d.text_color(color::muted_foreground()).hover(|s| s.bg(color::accent_hover()).text_color(color::foreground())))
                    .child(p.label())
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(ed) = w.folder_drag.space_editor.as_mut() {
                            ed.page = pi;
                        }
                        cx.notify();
                    })),
            );
        }

        let mut swatch_row = div().flex().items_center().justify_between().gap(px(4.));
        for i in 0..9 {
            let sid = page.swatch_id(i);
            let sel = cur_color == Some(sid.as_str());
            let stops: Vec<Hsla> = page
                .swatch(i)
                .into_iter()
                .filter_map(parse_hex)
                .map(|c| gpui::rgb(c).into())
                .collect();
            let k_sw = key.clone();
            let sid_click = sid.clone();
            let el: AnyElement = if stops.len() >= 2 {
                let r = g.menu_row_r;
                div()
                    .id(SharedString::from(format!("space-sw-{sid}")))
                    .relative()
                    .size(px(22.))
                    .flex_none()
                    .rounded(px(r))
                    .cursor_control()
                    .bg(linear_gradient(180., linear_color_stop(stops[0], 0.), linear_color_stop(stops[1], 1.)))
                    .children(crate::devtools::anchor_probe(format!("space-sw-{sid}")))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(r))
                            .when(sel, |d| d.border_2().border_color(color::ring()))
                            .when(!sel, |d| d.border_1().border_color(color::border())),
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        let _ = w.store.update_space_meta(&k_sw, |m| {
                            m.space_color = Some(sid_click.clone());
                        });
                        w.sync_active_space_theme(cx);
                    }))
                    .into_any_element()
            } else {
                let fill = stops.first().copied().unwrap_or_else(color::muted);
                div()
                    .relative()
                    .children(crate::devtools::anchor_probe(format!("space-sw-{sid}")))
                    .child(
                        Swatch::new(SharedString::from(format!("space-sw-{sid}")), fill)
                            .sized(22.)
                            .selected(sel)
                            .on_click(cx.listener(move |w, _, _, cx| {
                                let _ = w.store.update_space_meta(&k_sw, |m| {
                                    m.space_color = Some(sid_click.clone());
                                });
                                w.sync_active_space_theme(cx);
                            })),
                    )
                    .into_any_element()
            };
            swatch_row = swatch_row.child(el);
        }

        let k_reset = key.clone();
        let has_override = meta.space_color.is_some() || meta.space_intensity.is_some() || !matches!(appearance, SpaceAppearance::Auto);
        let color_head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_size(px(g.text_xs)).text_color(color::muted_foreground()).child(tr("颜色", "Color")))
            .when(has_override, |d| {
                d.child(
                    Button::ghost("space-ed-reset")
                        .sized(ButtonSize::Xs)
                        .relative()
                        .children(crate::devtools::anchor_probe("space-ed-reset"))
                        .label(tr("恢复默认", "Reset"))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(ed) = w.folder_drag.space_editor.as_mut() {
                                ed.live_intensity = None;
                            }
                            let _ = w.store.update_space_meta(&k_reset, |m| {
                                m.space_color = None;
                                m.space_intensity = None;
                                m.space_appearance = None;
                            });
                            w.sync_active_space_theme(cx);
                        })),
                )
            });

        let ws_live = cx.entity();
        let k_live = key.clone();
        let ws_end = cx.entity();
        let k_end = key.clone();
        let pct = format!("{}%", (intensity * 100.0).round() as u32);
        let intensity_section = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(g.text_xs)).text_color(color::muted_foreground()).child(tr("色彩浓度", "Color Intensity")))
                    .child(div().text_size(px(g.text_xs)).text_color(color::muted_foreground()).child(pct)),
            )
            .child(
                Slider::new("space-ed-intensity", intensity)
                    .ticks(&[0.0, 0.25, 0.5, 0.75, 1.0])
                    .snap(0.015)
                    .step(0.05)
                    .on_change(move |v, _, cx| {
                        let k = k_live.clone();
                        ws_live.update(cx, |w, cx| {
                            if let Some(ed) = w.folder_drag.space_editor.as_mut().filter(|e| e.key == k) {
                                ed.live_intensity = Some(v.clamp(0.0, 1.0));
                            }
                            w.sync_active_space_theme_live(cx);
                        });
                    })
                    .on_change_end(move |v, _, cx| {
                        let k = k_end.clone();
                        ws_end.update(cx, |w, cx| {
                            if let Some(ed) = w.folder_drag.space_editor.as_mut().filter(|e| e.key == k) {
                                ed.live_intensity = None;
                            }
                            let _ = w.store.update_space_meta(&k, |m| {
                                m.space_intensity = Some(v.clamp(0.0, 1.0));
                            });
                            w.sync_active_space_theme(cx);
                        });
                    }),
            );

        let app_seg = |id: &'static str, label: &'static str, val: SpaceAppearance| {
            let k_app = key.clone();
            Segment::new(id, label).selected(appearance == val).on_click(cx.listener(move |w, _, _, cx| {
                let _ = w.store.update_space_meta(&k_app, |m| {
                    m.space_appearance = Some(val.as_str().to_string());
                });
                w.sync_active_space_theme(cx);
            }))
        };
        let appearance_section = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_size(px(g.text_xs)).text_color(color::muted_foreground()).child(tr("外观", "Appearance")))
            .child(
                div()
                    .relative()
                    .w_full()
                    .children(crate::devtools::anchor_probe("space-ed-appearance"))
                    .child(
                        Segmented::new()
                            .named("space-ed-appearance")
                            .w_full()
                            .child(app_seg("sp-app-auto", tr("跟随系统", "System"), SpaceAppearance::Auto))
                            .child(app_seg("sp-app-light", tr("浅色", "Light"), SpaceAppearance::Light))
                            .child(app_seg("sp-app-dark", tr("深色", "Dark"), SpaceAppearance::Dark)),
                    ),
            );

        let (pos, corner) = hang(ed.bounds, Align::Start, Some(EDITOR_EST_H));
        let max_h = room(pos, corner);
        let edit_bounds = self.folder_drag.space_pill_bounds.clone();
        let pop = Popover::new("space-editor")
            .padded()
            .fit(max_h)
            .w(px(editor_w))
            .gap(px(10.))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if edit_bounds.borrow().get("__edit__").is_some_and(|b| b.contains(&ev.position)) {
                    return;
                }
                w.folder_drag.space_editor = None;
                cx.notify();
            }))
            .child(header)
            .child(name_section)
            .child(icon_picker_section)
            .child(Separator::new())
            .child(div().flex().flex_col().gap(px(6.)).child(color_head).child(page_tabs).child(swatch_row))
            .child(intensity_section)
            .child(appearance_section);

        Some(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(menu::margin())
                    .child(pop),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_space_emoji, apply_space_symbol, clear_space_icon, emoji_sections, has_custom_space_icon,
        palette_page_for_spec,
    };
    use fdl_core::top_folders::SpaceMeta;

    #[test]
    fn palette_page_lookup_maps_every_group() {
        assert_eq!(palette_page_for_spec(None), 0);
        assert_eq!(palette_page_for_spec(Some("brand-3")), 0);
        assert_eq!(palette_page_for_spec(Some("pair-2")), 1);
        assert_eq!(palette_page_for_spec(Some("pastel-0")), 2);
        assert_eq!(palette_page_for_spec(Some("drab-8")), 3);
        assert_eq!(palette_page_for_spec(Some("grey-4")), 4);
        assert_eq!(palette_page_for_spec(Some("#6CBAD9")), 0);
    }

    #[test]
    fn space_icon_and_symbol_are_mutually_exclusive_and_resettable() {
        let mut meta = SpaceMeta::default();
        assert!(!has_custom_space_icon(&meta));

        apply_space_symbol(&mut meta, "zap");
        assert_eq!(meta.space_symbol.as_deref(), Some("zap"));
        assert_eq!(meta.space_icon, None);
        assert!(has_custom_space_icon(&meta));

        apply_space_emoji(&mut meta, "🚀");
        assert_eq!(meta.space_icon.as_deref(), Some("🚀"));
        assert_eq!(meta.space_symbol, None);
        assert!(has_custom_space_icon(&meta));

        apply_space_symbol(&mut meta, "folder");
        assert_eq!(meta.space_symbol.as_deref(), Some("folder"));
        assert_eq!(meta.space_icon, None);
        assert!(!has_custom_space_icon(&meta));

        apply_space_emoji(&mut meta, "🌿");
        clear_space_icon(&mut meta);
        assert_eq!(meta.space_icon, None);
        assert_eq!(meta.space_symbol, None);
        assert!(!has_custom_space_icon(&meta));
    }

    #[test]
    fn emoji_sections_cover_recent_categories_and_search() {
        let all = emoji_sections("");
        assert_eq!(all.len(), 8);
        assert!(!all[0].emojis.is_empty());
        let found = emoji_sections("cat");
        assert_eq!(found.len(), 1);
        assert!(!found[0].emojis.is_empty());
        let empty = emoji_sections("zzzz_no_emoji");
        assert_eq!(empty.len(), 1);
        assert!(empty[0].emojis.is_empty());
    }
}
