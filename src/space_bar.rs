use crate::app::{RowMenu, View, Workspace};
use crate::design::{Align, Button, ButtonSize, MenuItem, MenuSeparator, Pointer, Popover, color, hang, menu, room};
use crate::settings::tr;
use crate::theme::{self, Theme};
use crate::themes::space_theme::{self, SpaceLook, resolved_space_symbol};
use crate::ui::{TipExt, icon, ui_text};
use fdl_core::top_folders::SpaceMeta;
use gpui::{prelude::FluentBuilder, *};

pub const SPACE_BAR_H: f32 = 40.;
const SWITCHER_MIN_W: f32 = 148.;
const SWITCHER_MAX_W: f32 = 220.;

fn has_space_badge(meta: &SpaceMeta) -> bool {
    let emoji = meta.space_icon.as_deref().map(str::trim).is_some_and(|s| !s.is_empty());
    let custom_sym = resolved_space_symbol(meta.space_symbol.as_deref()) != "folder";
    emoji || custom_sym || space_theme::is_tinted(meta.space_color.as_deref(), meta.space_intensity)
}

impl Workspace {
    pub(crate) fn render_space_bar(&self, active_look: &SpaceLook, tinted: bool, cx: &mut Context<Self>) -> AnyElement {
        let active = self.resolved_active_space();
        self.folder_drag.space_pill_bounds.borrow_mut().clear();

        let space_dark = tinted.then_some(active_look.dark);
        let u = theme::ui_font();
        let grow = (u - 13.).max(0.) * 2.;
        let pill_h = 28. + grow;
        let hover_bg = if tinted { active_look.hover } else { Theme::sidebar_glass_hover() };
        let selected_bg = if tinted { active_look.active_pill } else { Theme::sidebar_glass_selected() };
        let base_fg = if tinted { active_look.ink } else { Theme::sidebar_glass_text() };
        let muted_fg = if tinted { active_look.muted } else { Theme::sidebar_glass_text().opacity(0.65) };
        let divider_bg = if tinted { active_look.muted.opacity(0.25) } else { Theme::line_divider() };

        let settings_btn = Button::ghost("ft-settings")
            .sized(ButtonSize::Xs)
            .on_dark(space_dark)
            .relative()
            .icon("settings-gear")
            .selected(self.view == View::Settings)
            .tip(tr("设置", "Settings"), Some(crate::shortcuts::hint("workspace::OpenSettings", "⌘ + ,")))
            .children(crate::devtools::row_probe(tr("设置", "Settings")))
            .children(crate::devtools::anchor_probe("ft-settings"))
            .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Settings, cx)));

        let (left_slot, edit_btn): (AnyElement, Option<Button>) = match active {
            None => {
                let add_pill = div()
                    .id("space-bar-add")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(pill_h))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(7.))
                    .cursor_control()
                    .hover(move |s| s.bg(hover_bg))
                    .tip(tr("添加空间", "Add Space"), Some(crate::shortcuts::hint("workspace::OpenFolder", "⌘ + ⇧ + O")))
                    .children(crate::devtools::anchor_probe("space-bar-add"))
                    .child(icon("folder-plus", 14., muted_fg).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(u))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(base_fg)
                            .child(tr("添加空间", "Add Space")),
                    )
                    .on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx)))
                    .into_any_element();
                (add_pill, None)
            }
            Some((_, key, name, meta)) => {
                let switcher_open = self.folder_drag.space_switcher.is_some();
                let s_look = self.space_look_on(&meta, active_look.dark);
                let has_color = space_theme::is_tinted(meta.space_color.as_deref(), meta.space_intensity);
                let emoji = meta.space_icon.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                let sym = resolved_space_symbol(meta.space_symbol.as_deref()).to_string();
                let ic_fg = if has_color { s_look.badge_fg } else { base_fg };
                let glyph: AnyElement = match emoji {
                    Some(em) => div().flex_none().text_size(px(u)).line_height(px(u + 3.)).child(em).into_any_element(),
                    None => icon(&sym, 14., ic_fg).flex_none().into_any_element(),
                };
                let chev_fg = if has_color { s_look.badge_fg.opacity(0.65) } else { muted_fg.opacity(0.7) };
                let rec = self.folder_drag.space_pill_bounds.clone();
                let click_lookup = self.folder_drag.space_pill_bounds.clone();
                let ctx_k = key.clone();
                let switcher = div()
                    .id("space-bar-switcher")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(pill_h))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(7.))
                    .cursor_control()
                    .when(switcher_open, |d| {
                        d.bg(if has_color { s_look.badge_bg } else { selected_bg })
                            .when(has_color, |d| d.border_1().border_color(s_look.accent.opacity(0.5)))
                    })
                    .when(!switcher_open && has_color, |d| {
                        d.bg(s_look.badge_bg.opacity(0.75))
                            .hover(move |s| s.bg(s_look.badge_bg))
                    })
                    .when(!switcher_open && !has_color, |d| d.hover(move |s| s.bg(hover_bg)))
                    .when(!switcher_open, |d| d.tip(name.as_str(), None))
                    .children(crate::devtools::anchor_probe("space-bar-switcher"))
                    .child(canvas(move |b, _, _| { rec.borrow_mut().insert("__switcher__".into(), b); }, |_, _, _, _| {}).absolute().inset_0())
                    .child(glyph)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(u))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if has_color && switcher_open { s_look.badge_fg } else { base_fg })
                            .child(ui_text(name)),
                    )
                    .child(icon("chevrons-up-down", 12., chev_fg).flex_none())
                    .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        w.folder_drag.space_switcher = None;
                        w.folder_drag.space_editor = None;
                        w.folder_drag.fav_menu = None;
                        w.row_menu = Some(RowMenu {
                            id: crate::shared_store::top_row(&ctx_k),
                            pos: ev.position,
                            corner: Anchor::BottomLeft,
                            sub: false,
                            batch: false,
                            from: None,
                        });
                        window.focus(&w.focus, cx);
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        if w.folder_drag.space_switcher.is_some() {
                            w.folder_drag.space_switcher = None;
                            cx.notify();
                            return;
                        }
                        w.row_menu = None;
                        w.folder_drag.fav_menu = None;
                        w.folder_drag.space_editor = None;
                        let b = click_lookup.borrow().get("__switcher__").copied()
                            .unwrap_or_else(|| Bounds::new(point(px(14.), window.viewport_size().height - px(44.)), size(px(160.), px(28.))));
                        w.folder_drag.space_switcher = Some(b);
                        cx.notify();
                    }))
                    .into_any_element();

                let edit_key = key;
                let edit_lookup = self.folder_drag.space_pill_bounds.clone();
                let edit_rec = self.folder_drag.space_pill_bounds.clone();
                let edit_open = self.folder_drag.space_editor.as_ref().is_some_and(|e| e.key == edit_key);
                let edit = Button::ghost("space-bar-edit")
                    .sized(ButtonSize::Xs)
                    .on_dark(space_dark)
                    .relative()
                    .icon("palette")
                    .selected(edit_open)
                    .has_popup()
                    .tip(tr("自定义空间", "Customize Space"), None)
                    .children(crate::devtools::anchor_probe("space-bar-edit"))
                    .child(canvas(move |b, _, _| { edit_rec.borrow_mut().insert("__edit__".into(), b); }, |_, _, _, _| {}).absolute().inset_0())
                    .on_click(cx.listener(move |w, _, window, cx| {
                        if w.folder_drag.space_editor.as_ref().is_some_and(|e| e.key == edit_key) {
                            w.folder_drag.space_editor = None;
                            cx.notify();
                            return;
                        }
                        let b = edit_lookup.borrow().get("__edit__").copied()
                            .or_else(|| edit_lookup.borrow().get("__switcher__").copied())
                            .unwrap_or_else(|| Bounds::new(point(px(14.), window.viewport_size().height - px(44.)), size(px(26.), px(26.))));
                        w.open_space_editor(&edit_key, b, window, cx);
                    }));
                (switcher, Some(edit))
            }
        };

        div()
            .flex_none()
            .w_full()
            .pb(px(4.))
            .flex()
            .flex_col()
            .child(div().h(px(0.5)).mx(px(crate::sidebar::SB_X)).bg(divider_bg))
            .child(
                div()
                    .h(px(SPACE_BAR_H + grow))
                    .px(px(crate::sidebar::SB_X))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(left_slot)
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .children(edit_btn)
                            .child(settings_btn),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_space_switcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bounds = self.folder_drag.space_switcher?;
        let spaces = self.visible_spaces();
        if spaces.is_empty() { return None; }
        let active_key = self.resolved_active_space().map(|s| s.1);
        let dark = theme::dark();
        let u = theme::ui_font();
        let any_badge = spaces.iter().any(|(_, _, _, m)| has_space_badge(m));
        let est_h = menu::PAD * 2. + (spaces.len() + 1) as f32 * menu::ROW_H + menu::SEP_H;
        let (pos, corner) = hang(bounds, Align::Start, Some(est_h));
        let max_h = room(pos, corner);
        let switcher_bounds = self.folder_drag.space_pill_bounds.clone();

        let mut pop = Popover::new("space-switcher")
            .menu()
            .when(est_h > max_h, |p| p.fit(max_h))
            .min_w(px(SWITCHER_MIN_W))
            .max_w(px(SWITCHER_MAX_W))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if switcher_bounds.borrow().get("__switcher__").is_some_and(|b| b.contains(&ev.position)) {
                    return;
                }
                w.folder_drag.space_switcher = None;
                cx.notify();
            }))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                w.folder_drag.space_switcher = None;
                cx.notify();
            }));

        for (_, key, name, meta) in spaces {
            let is_active = active_key.as_deref() == Some(key.as_str());
            let has_color = space_theme::is_tinted(meta.space_color.as_deref(), meta.space_intensity);
            let s_look = self.space_look_on(&meta, dark);
            let emoji = meta.space_icon.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let sym = resolved_space_symbol(meta.space_symbol.as_deref()).to_string();
            let check = div()
                .w(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(is_active, |d| d.child(icon("check", 14., color::foreground())));
            let leading: AnyElement = if any_badge {
                let badge: Option<AnyElement> = if let Some(em) = emoji {
                    Some(div().flex_none().text_size(px(u)).line_height(px(u + 3.)).child(em).into_any_element())
                } else if sym != "folder" {
                    Some(icon(&sym, 14., if has_color { s_look.accent } else { color::muted_foreground() }).flex_none().into_any_element())
                } else if has_color {
                    Some(div().size(px(7.)).flex_none().rounded_full().bg(s_look.accent).into_any_element())
                } else {
                    None
                };
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(check)
                    .child(div().w(px(14.)).flex_none().flex().items_center().justify_center().children(badge))
                    .into_any_element()
            } else {
                check.into_any_element()
            };
            let click_k = key.clone();
            let ctx_k = key.clone();
            pop = pop.child(
                MenuItem::new(SharedString::from(format!("space-sw-item-{key}")))
                    .leading(leading)
                    .label(name)
                    .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        w.folder_drag.space_switcher = None;
                        w.row_menu = Some(RowMenu {
                            id: crate::shared_store::top_row(&ctx_k),
                            pos: ev.position,
                            corner: Anchor::BottomLeft,
                            sub: false,
                            batch: false,
                            from: None,
                        });
                        window.focus(&w.focus, cx);
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.folder_drag.space_switcher = None;
                        if !is_active {
                            w.switch_space_in(&click_k, window, cx);
                        } else {
                            w.open_folder(&crate::shared_store::top_row(&click_k), window, cx);
                        }
                    })),
            );
        }

        let add_item = if any_badge {
            MenuItem::new("space-sw-add").leading(div().w(px(34.)).flex_none())
        } else {
            MenuItem::new("space-sw-add").inset()
        };
        pop = pop
            .child(MenuSeparator::new())
            .child(
                add_item
                    .label(tr("添加空间…", "Add Space…"))
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.folder_drag.space_switcher = None;
                        w.open_folder_dialog(window, cx);
                    })),
            );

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
