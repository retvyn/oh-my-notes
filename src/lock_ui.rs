use crate::design::{Button, ButtonSize, MenuItem, R, Toast, ToastTone, color, geo, icon, space};
use crate::settings::{Lang, label, lang};
use crate::ui::{TipExt, TipSide, ui_para, ui_text};
use fdl_core::lock::{LockedBy, LockedError};
use gpui::prelude::FluentBuilder;
use gpui::*;

fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match lang() {
        Lang::Zh => zh,
        Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    }
}

fn fmt1(en: &str, zh: &str, arg: &str) -> String {
    let tpl = match lang() {
        Lang::Zh => zh,
        Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    };
    tpl.replacen("{}", arg, 1)
}

fn fmt2(en: &str, zh: &str, first: &str, second: &str) -> String {
    let tpl = match lang() {
        Lang::Zh => zh,
        Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    };
    tpl.replacen("{}", first, 1).replacen("{}", second, 1)
}

pub fn locked_message(err: &anyhow::Error) -> Option<String> {
    let locked = LockedError::from_anyhow(err)?;
    Some(describe_locked_error(locked))
}

pub fn describe_locked_error(err: &LockedError) -> String {
    match err.by {
        LockedBy::Own => fmt1(
            "“{}” is locked. Unlock it to make changes.",
            "「{}」已锁定，解锁后才能修改",
            &err.title,
        ),
        LockedBy::Top if err.title == err.folder => fmt1(
            "“{}” is locked. Unlock it to make changes.",
            "「{}」已锁定，解锁后才能修改",
            &err.title,
        ),
        LockedBy::Folder(_) | LockedBy::Top => fmt2(
            "“{}” is in the locked folder “{}”. Unlock the folder to make changes.",
            "「{}」所在的文件夹「{}」已锁定，解锁后才能修改",
            &err.title,
            &err.folder,
        ),
    }
}

pub fn render_title_lock_badge(
    by: &LockedBy,
    folder_name: &str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let own = *by == LockedBy::Own;
    let tip_text = if own {
        pick("Locked — click to unlock", "已锁定，点击解锁").to_string()
    } else if folder_name.is_empty() {
        pick("Locked with its folder", "随所在的文件夹锁定").to_string()
    } else {
        fmt1(
            "Locked with folder “{}”",
            "随文件夹「{}」锁定，点击查看",
            folder_name,
        )
    };
    Button::ghost("doc-lock")
        .sized(ButtonSize::Xs)
        .icon("lock")
        .tip_label(tip_text, TipSide::Below)
        .on_click(on_click)
        .into_any_element()
}

pub fn render_sidebar_lock_icon(by: &LockedBy) -> AnyElement {
    let fg = match by {
        LockedBy::Own => color::muted_foreground(),
        LockedBy::Folder(_) | LockedBy::Top => color::disabled(),
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(icon("lock", 12., fg))
        .into_any_element()
}

pub fn render_readonly_banner(
    by: &LockedBy,
    folder_name: &str,
    on_unlock: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let g = geo();
    let (message, action_label) = match by {
        LockedBy::Own => (
            pick("This document is locked (read-only)", "此文档已锁定（只读）").to_string(),
            pick("Unlock", "解锁"),
        ),
        LockedBy::Folder(_) | LockedBy::Top => {
            let msg = if folder_name.is_empty() {
                pick("Locked with its folder (read-only)", "随所在的文件夹锁定（只读）").to_string()
            } else {
                fmt1(
                    "Locked with folder “{}” (read-only)",
                    "随文件夹「{}」锁定（只读）",
                    folder_name,
                )
            };
            (msg, pick("Unlock Folder", "解锁文件夹"))
        }
    };
    div()
        .id("doc-lock-banner")
        .w_full()
        .flex_none()
        .px(px(space::S3))
        .py(px(space::S2))
        .rounded(px(R))
        .bg(color::muted_half())
        .border_1()
        .border_color(color::border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(space::S3))
        .font_family(crate::theme::ui_family())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(space::S2))
                .child(icon("lock", 14., color::muted_foreground()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(g.text_xs))
                        .line_height(px(crate::design::text::xs_line()))
                        .text_color(color::muted_foreground())
                        .child(ui_text(SharedString::from(message)).optical()),
                ),
        )
        .child(
            Button::outline("doc-lock-banner-unlock")
                .sized(ButtonSize::Xs)
                .icon("lock-open")
                .label(label(action_label))
                .on_click(on_unlock),
        )
        .into_any_element()
}

pub fn build_lock_menu_item(
    id: impl Into<ElementId>,
    by: Option<&LockedBy>,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> MenuItem {
    let locked = by.is_some();
    let row = MenuItem::new(id)
        .icon(if locked { "lock-open" } else { "lock" })
        .label(label(if locked {
            pick("Unlock", "解锁")
        } else {
            pick("Lock", "锁定")
        }));
    match by {
        None => row.on_click(move |_, window, cx| on_toggle(true, window, cx)),
        Some(LockedBy::Own) => row.on_click(move |_, window, cx| on_toggle(false, window, cx)),
        Some(LockedBy::Folder(_) | LockedBy::Top) => row
            .disabled(true)
            .description(pick("Locked with its folder", "随所在的文件夹锁定")),
    }
}

pub fn build_folder_lock_menu_item(
    id: impl Into<ElementId>,
    by: Option<&LockedBy>,
    is_top_folder: bool,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> MenuItem {
    let locked = by.is_some();
    let title = if locked {
        if is_top_folder {
            pick("Unlock Space", "解锁空间")
        } else {
            pick("Unlock Folder", "解锁文件夹")
        }
    } else if is_top_folder {
        pick("Lock Space", "锁定空间")
    } else {
        pick("Lock Folder", "锁定文件夹")
    };
    let row = MenuItem::new(id)
        .icon(if locked { "lock-open" } else { "lock" })
        .label(label(title));
    match by {
        None => row.on_click(move |_, window, cx| on_toggle(true, window, cx)),
        Some(LockedBy::Own) => row.on_click(move |_, window, cx| on_toggle(false, window, cx)),
        Some(LockedBy::Top) if is_top_folder => {
            row.on_click(move |_, window, cx| on_toggle(false, window, cx))
        }
        Some(LockedBy::Folder(_) | LockedBy::Top) => row
            .disabled(true)
            .description(pick("Locked with its parent folder", "随上级文件夹锁定")),
    }
}

pub fn locked_status_toast(locked: bool) -> Toast {
    Toast::new(
        ToastTone::Success,
        if locked {
            pick("Locked", "已锁定")
        } else {
            pick("Unlocked", "已解锁")
        },
    )
}

pub fn refused_locked_toast(
    by: &LockedBy,
    folder_name: &str,
    on_unlock: impl Fn(&mut Window, &mut App) + 'static,
) -> Toast {
    let (desc, action_label) = match by {
        LockedBy::Own => (
            pick(
                "Unlock it to edit, rename, move or delete it",
                "解锁后才能编辑、重命名、移动或删除",
            )
            .to_string(),
            pick("Unlock", "解锁"),
        ),
        LockedBy::Folder(_) | LockedBy::Top => {
            let d = if folder_name.is_empty() {
                pick(
                    "Its folder is locked. Unlock the folder to change it",
                    "所在的文件夹已锁定，解锁文件夹后才能修改",
                )
                .to_string()
            } else {
                fmt1(
                    "Folder “{}” is locked. Unlock the folder to change it",
                    "所在的文件夹「{}」已锁定，解锁文件夹后才能修改",
                    folder_name,
                )
            };
            (d, pick("Unlock Folder", "解锁文件夹"))
        }
    };
    Toast::new(ToastTone::Info, pick("Locked", "已锁定"))
        .description(desc)
        .action(label(action_label), on_unlock)
}

pub fn locked_child_blocks_delete_toast(err: &LockedError) -> Toast {
    Toast::new(ToastTone::Info, pick("Cannot Delete Folder", "无法删除文件夹"))
        .description(describe_locked_error(err))
}

pub fn render_lock_notice_card(
    by: &LockedBy,
    folder_name: &str,
    on_unlock: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
) -> AnyElement {
    let g = geo();
    let title = pick("Document Locked", "文档已锁定");
    let body = match by {
        LockedBy::Own => pick(
            "Opened read-only to prevent accidental edits, moves, or deletion.",
            "当前为只读状态，防止误编辑、移动或删除。",
        )
        .to_string(),
        LockedBy::Folder(_) | LockedBy::Top => fmt1(
            "Read-only because folder “{}” is locked.",
            "随文件夹「{}」保持只读锁定状态。",
            folder_name,
        ),
    };
    div()
        .w_full()
        .px(px(space::S4))
        .py(px(space::S3))
        .rounded(px(R))
        .bg(color::card())
        .border_1()
        .border_color(color::border())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(space::S3))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_start()
                .gap(px(space::S2))
                .child(div().pt(px(2.)).child(icon("lock", 16., color::muted_foreground())))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(space::S1))
                        .child(
                            div()
                                .text_size(px(g.text))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color::foreground())
                                .child(ui_text(SharedString::from(title)).optical()),
                        )
                        .child(
                            div()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .child(ui_para(SharedString::from(body))),
                        ),
                ),
        )
        .when_some(on_unlock, |d, f| {
            d.child(
                Button::outline("lock-notice-unlock")
                    .sized(ButtonSize::Sm)
                    .icon("lock-open")
                    .label(label(if *by == LockedBy::Own {
                        pick("Unlock", "解锁")
                    } else {
                        pick("Unlock Folder", "解锁文件夹")
                    }))
                    .on_click(move |ev, window, cx| f(ev, window, cx)),
            )
        })
        .into_any_element()
}

pub const INTEGRATION_HOOKS: &str = "\
Wave 2 UI Integration Hooks for F1 (src/lock_ui.rs):
1. src/main.rs: keep `mod lock_ui;` (remove #[allow(dead_code)] once wired)
2. src/docmenu.rs & src/sidebar.rs:
   - Insert `lock_ui::build_lock_menu_item` in page '...' menu and sidebar document row menu.
   - Insert `lock_ui::build_folder_lock_menu_item` in subfolder and top-level space context menus.
   - Render `lock_ui::render_sidebar_lock_icon` beside locked rows in sidebar tree.
3. src/app.rs & src/editor/view.rs:
   - Render `lock_ui::render_title_lock_badge` next to the open page title when locked.
   - Render `lock_ui::render_readonly_banner` above the editor viewport when locked, and put Editor/Board/Table into read-only mode.
   - On blocked edit/rename/move/delete/create attempts, call `self.show_toast_with(lock_ui::refused_locked_toast(...), cx)`.
4. src/l10n/*.rs: add translations for F1 UI strings and switch `pick`/`fmt1`/`fmt2` to `tr`/`localized_format!`.
";

#[cfg(test)]
mod tests {
    use super::{describe_locked_error, locked_message};
    use fdl_core::lock::{LockedBy, LockedError};

    #[test]
    fn locked_error_formatting_handles_own_folder_and_top() {
        let own = LockedError {
            title: "Contract".into(),
            by: LockedBy::Own,
            folder: String::new(),
        };
        let msg_own = describe_locked_error(&own);
        assert!(msg_own.contains("Contract"));

        let folder = LockedError {
            title: "Report".into(),
            by: LockedBy::Folder("f1".into()),
            folder: "Work".into(),
        };
        let msg_folder = describe_locked_error(&folder);
        assert!(msg_folder.contains("Report"));
        assert!(msg_folder.contains("Work"));

        let wrapped: anyhow::Error = own.clone().into();
        assert_eq!(locked_message(&wrapped), Some(msg_own));

        let other = anyhow::anyhow!("plain io error");
        assert_eq!(locked_message(&other), None);
    }
}
