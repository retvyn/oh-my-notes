use crate::app::{View, Workspace};
use crate::design::{Button, ButtonSize, MenuItem, MenuSeparator, Pointer, Popover};
use crate::settings::{display_title, tr};
use crate::theme::{self, Theme};
use crate::themes::space_theme::SpaceLook;
use crate::ui::{TipExt, icon, ui_text};
use fdl_core::top_folders::FavoriteEntry;
use gpui::{prelude::FluentBuilder, *};

pub const FAV_TILE_H: f32 = 47.;
pub const FAV_GAP: f32 = 8.;
pub const FAV_MIN_W: f32 = 46.;
pub const FAV_R: f32 = crate::design::R;

pub fn favorite_cols(count: usize, avail_w: f32) -> usize {
    let max_cols = ((avail_w + FAV_GAP) / (FAV_MIN_W + FAV_GAP)).floor().clamp(1.0, 4.0) as usize;
    match count {
        0 | 1 => 1,
        2 => 2.min(max_cols),
        3 | 5 | 6 => 3.min(max_cols),
        _ => 4.min(max_cols),
    }
}

impl Workspace {
    pub(crate) fn is_favoritable_doc(&self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() { return false; }
        let target = self.note_or(id);
        self.entries.iter().any(|e| e.id == target && !e.top.is_empty() && (e.meta.folder.is_none() || e.note.is_some()))
    }

    pub(crate) fn fav_target_for(&self, id: &str) -> Option<FavoriteEntry> {
        if crate::shared_store::top_of_row(id).is_some() { return None; }
        let target = self.note_or(id);
        let e = self.entries.iter().find(|e| e.id == target)?;
        if e.top.is_empty() || (e.meta.folder.is_some() && e.note.is_none()) { return None; }
        Some(FavoriteEntry {
            folder_key: e.top.clone(),
            doc_id: e.id.clone(),
            title: e.title.clone(),
            icon: e.icon.clone(),
        })
    }

    pub(crate) fn is_doc_favorite(&self, id: &str) -> bool {
        self.fav_target_for(id).is_some_and(|f| self.store.is_favorite(&f.folder_key, &f.doc_id))
    }

    pub(crate) fn pin_doc_to_favorites(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.fav_target_for(id) else { return };
        let _ = self.store.add_favorite(entry);
        cx.notify();
    }

    pub(crate) fn toggle_doc_favorite(&mut self, id: &str, cx: &mut Context<Self>) {
        self.row_menu = None;
        let Some(entry) = self.fav_target_for(id) else { return };
        if self.store.is_favorite(&entry.folder_key, &entry.doc_id) {
            let _ = self.store.remove_favorite(&entry.folder_key, &entry.doc_id);
        } else {
            let _ = self.store.add_favorite(entry);
        }
        cx.notify();
    }

    pub(crate) fn open_favorite(&mut self, folder_key: &str, doc_id: &str, new_tab: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.folder_drag.fav_menu = None;
        self.row_menu = None;
        self.activate_space_only(folder_key, cx);
        let _ = self.store.set_space_last_doc(folder_key, Some(doc_id.to_string()));
        if new_tab {
            self.open_in_new_tab(doc_id, true, window, cx);
        } else {
            self.open(doc_id, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn render_favorites(&self, look: &SpaceLook, tinted: bool, avail_w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let favs = self.store.favorites();
        let dragging = self.folder_drag.active.as_ref().is_some_and(|d| d.started && self.is_favoritable_doc(&d.id));
        let drop_hot = self.folder_drag.fav_hovering_drop && dragging;
        let rec = self.folder_drag.fav_drop_bounds.clone();
        let fg = if tinted { look.ink } else { Theme::sidebar_glass_text() };
        let muted = if tinted { look.muted } else { Theme::sidebar_glass_text().opacity(0.62) };
        let u = theme::ui_font();
        let tile_h = FAV_TILE_H + (u - 13.).max(0.) * 3.;

        if favs.is_empty() {
            let dismissed = self.store.favorites_hint_dismissed();
            if dismissed && !dragging {
                rec.set(None);
                return None;
            }
            let h = if dismissed { 38. + (u - 13.).max(0.) * 2. } else { tile_h };
            let prompt = if dragging {
                tr("松开以置顶到全局收藏", "Drop to pin to Favorites")
            } else {
                tr("拖入笔记设为全局收藏", "Drag notes here to favorite")
            };
            let card = div()
                .id("fav-empty-drop")
                .relative()
                .h(px(h))
                .w_full()
                .px(px(10.))
                .rounded(px(FAV_R))
                .flex()
                .items_center()
                .gap(px(8.))
                .bg(if drop_hot { look.fav_hover } else { look.fav_fill })
                .when(drop_hot, |d| d.border_2().border_color(look.accent))
                .when(!drop_hot, |d| d.border_1().border_color(look.fav_rim.opacity(0.45)))
                .child(canvas(move |b, _, _| rec.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                .child(icon("star", 14., if drop_hot { look.accent } else { muted }).flex_none())
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                    .text_size(px(theme::ui_font_small())).text_color(if drop_hot { fg } else { muted }).child(prompt))
                .when(!dismissed && !dragging, |d| {
                    d.child(
                        Button::ghost("fav-hint-dismiss")
                            .sized(ButtonSize::Xs)
                            .on_dark(tinted.then_some(look.dark))
                            .icon("x")
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|w, _, _, cx| {
                                let _ = w.store.set_favorites_hint_dismissed(true);
                                cx.notify();
                            })),
                    )
                });
            return Some(div().flex_none().px(px(crate::sidebar::SB_X)).pt(px(6.)).pb(px(8.)).child(card).into_any_element());
        }

        let cols = favorite_cols(favs.len(), avail_w);
        let spaces = self.store.top_spaces();
        let multi_space = spaces.iter().filter(|s| s.3.is_none()).count() > 1;
        let mut grid = div().flex().flex_col().gap(px(FAV_GAP));
        for row in favs.chunks(cols) {
            let mut line = div().flex().items_center().gap(px(FAV_GAP));
            for fav in row {
                let entry = self.entries.iter().find(|e| e.id == fav.doc_id);
                let live_title = entry.map(|e| display_title(&e.title)).unwrap_or_else(|| display_title(&fav.title));
                let live_icon = entry.and_then(|e| e.icon.clone()).or_else(|| fav.icon.clone());
                let glyph = entry.map(|e| crate::search::file_glyph(&e.meta)).unwrap_or("doc");
                let space_name = multi_space
                    .then(|| spaces.iter().find(|s| s.0 == fav.folder_key).map(|s| s.1.as_str()))
                    .flatten();
                let tip = match space_name {
                    Some(sn) => format!("{live_title} · {sn}"),
                    None => live_title.clone(),
                };
                let active = self.view == View::Doc && self.current.as_deref() == Some(fav.doc_id.as_str());
                let fill = if active { look.fav_active } else { look.fav_fill };
                let hover_fill = if active { look.fav_active } else { look.fav_hover };
                let ic_fg = if active { look.accent } else if tinted { look.toolbar } else { Theme::icon() };
                let fk_click = fav.folder_key.clone();
                let doc_click = fav.doc_id.clone();
                let fk_mid = fav.folder_key.clone();
                let doc_mid = fav.doc_id.clone();
                let fk_ctx = fav.folder_key.clone();
                let doc_ctx = fav.doc_id.clone();
                let tile_id = SharedString::from(format!("fav-{}-{}", fav.folder_key, fav.doc_id));
                let tile = div()
                    .id(tile_id)
                    .flex_1()
                    .min_w_0()
                    .h(px(tile_h))
                    .px(px(6.))
                    .rounded(px(FAV_R))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .cursor_control()
                    .bg(fill)
                    .hover(move |s| s.bg(hover_fill))
                    .when(active, |d| d.border_2().border_color(look.fav_rim))
                    .when(!active, |d| d.border_1().border_color(look.fav_rim.opacity(0.35)))
                    .tip(&tip, None)
                    .child(match live_icon {
                        Some(em) if !em.is_empty() => div().text_size(px(u + 3.)).line_height(px(u + 5.)).child(em).into_any_element(),
                        _ => icon(glyph, 17., ic_fg).into_any_element(),
                    })
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px((u - if cols >= 3 { 2.5 } else { 1.5 }).max(10.)))
                            .line_height(px((u - if cols >= 3 { 0. } else { -1. }).max(13.)))
                            .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                            .text_color(if active { fg } else { muted })
                            .child(ui_text(live_title)),
                    )
                    .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        w.row_menu = None;
                        w.folder_drag.space_switcher = None;
                        w.folder_drag.space_editor = None;
                        w.folder_drag.fav_menu = Some((fk_ctx.clone(), doc_ctx.clone(), ev.position));
                        window.focus(&w.focus, cx);
                        cx.notify();
                    }))
                    .on_mouse_up(MouseButton::Middle, cx.listener(move |w, _, window, cx| {
                        w.open_favorite(&fk_mid, &doc_mid, true, window, cx);
                    }))
                    .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| {
                        w.open_favorite(&fk_click, &doc_click, ev.modifiers().secondary(cx), window, cx);
                    }));
                line = line.child(tile);
            }
            grid = grid.child(line);
        }

        let box_wrap = div()
            .relative()
            .rounded(px(FAV_R + 2.))
            .when(drop_hot, |d| d.p(px(2.)).border_2().border_color(look.accent))
            .child(canvas(move |b, _, _| rec.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
            .child(grid);
        Some(div().flex_none().px(px(crate::sidebar::SB_X)).pt(px(6.)).pb(px(10.)).child(box_wrap).into_any_element())
    }

    pub(crate) fn render_fav_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (fk, doc_id, pos) = self.folder_drag.fav_menu.clone()?;
        let favs = self.store.favorites();
        let idx = favs.iter().position(|f| f.folder_key == fk && f.doc_id == doc_id)?;
        let len = favs.len();
        let (fk_open, doc_open) = (fk.clone(), doc_id.clone());
        let (fk_tab, doc_tab) = (fk.clone(), doc_id.clone());
        let (fk_left, doc_left) = (fk.clone(), doc_id.clone());
        let (fk_right, doc_right) = (fk.clone(), doc_id.clone());
        let (fk_rem, doc_rem) = (fk, doc_id);
        let menu = Popover::new("fav-menu")
            .menu()
            .w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(|w, _, _, cx| {
                w.folder_drag.fav_menu = None;
                cx.notify();
            }))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                w.folder_drag.fav_menu = None;
                cx.notify();
            }))
            .child(
                MenuItem::new("fav-open")
                    .icon("doc")
                    .label(tr("打开", "Open"))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.open_favorite(&fk_open, &doc_open, false, window, cx);
                    })),
            )
            .child(
                MenuItem::new("fav-tab")
                    .icon("plus")
                    .label(tr("在新标签页中打开", "Open in New Tab"))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.open_favorite(&fk_tab, &doc_tab, true, window, cx);
                    })),
            )
            .child(MenuSeparator::new())
            .child(
                MenuItem::new("fav-left")
                    .icon("chevron-left")
                    .label(tr("向左移", "Move Left"))
                    .disabled(idx == 0)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.folder_drag.fav_menu = None;
                        if idx > 0 {
                            let _ = w.store.reorder_favorite(&fk_left, &doc_left, idx - 1);
                        }
                        cx.notify();
                    })),
            )
            .child(
                MenuItem::new("fav-right")
                    .icon("chevron-right")
                    .label(tr("向右移", "Move Right"))
                    .disabled(idx + 1 >= len)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.folder_drag.fav_menu = None;
                        if idx + 1 < len {
                            let _ = w.store.reorder_favorite(&fk_right, &doc_right, idx + 1);
                        }
                        cx.notify();
                    })),
            )
            .child(MenuSeparator::new())
            .child(
                MenuItem::new("fav-remove")
                    .icon("pin-off")
                    .label(tr("取消全局收藏", "Unpin from Favorites"))
                    .destructive(true)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.folder_drag.fav_menu = None;
                        let _ = w.store.remove_favorite(&fk_rem, &doc_rem);
                        cx.notify();
                    })),
            );
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(pos)
                    .snap_to_window_with_margin(crate::design::menu::margin())
                    .child(menu),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::favorite_cols;

    #[test]
    fn favorite_grid_balances_columns_for_count_and_width() {
        assert_eq!(favorite_cols(0, 220.), 1);
        assert_eq!(favorite_cols(1, 220.), 1);
        assert_eq!(favorite_cols(2, 220.), 2);
        assert_eq!(favorite_cols(3, 220.), 3);
        assert_eq!(favorite_cols(4, 220.), 4);
        assert_eq!(favorite_cols(5, 220.), 3);
        assert_eq!(favorite_cols(6, 220.), 3);
        assert_eq!(favorite_cols(7, 220.), 4);
        assert_eq!(favorite_cols(8, 220.), 4);
        assert_eq!(favorite_cols(4, 150.), 2);
        assert_eq!(favorite_cols(4, 90.), 1);
    }
}
