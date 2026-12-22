use crate::design::{
    Button, ButtonSize, Dialog, Field, Label, MenuItem, R, Spinner, color, geo, icon, scrim, space,
};
use crate::input::TextField;
use crate::settings::{Lang, label, lang};
use crate::ui::{TipExt, TipSide, ui_para, ui_text};
use fdl_core::doc_crypto::{CryptoError, SecretString};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;

pub const MIN_DOC_PASSWORD: usize = 8;
pub const MAX_DOC_PASSWORD: usize = 256;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoTarget {
    Document { id: String, title: String },
    Folder { id: String, name: String },
}

impl CryptoTarget {
    pub fn id(&self) -> &str {
        match self {
            CryptoTarget::Document { id, .. } | CryptoTarget::Folder { id, .. } => id,
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            CryptoTarget::Document { title, .. } => title,
            CryptoTarget::Folder { name, .. } => name,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, CryptoTarget::Folder { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoDialogKind {
    SetPassword,
    Unlock,
    ChangePassword,
    RemovePassword,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoSubmit {
    SetPassword {
        target: CryptoTarget,
        password: SecretString,
    },
    Unlock {
        target: CryptoTarget,
        password: SecretString,
    },
    ChangePassword {
        target: CryptoTarget,
        old_password: SecretString,
        new_password: SecretString,
    },
    RemovePassword {
        target: CryptoTarget,
        password: SecretString,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordStrength {
    pub score: u8,
    pub label: &'static str,
    pub hint: Option<String>,
}

pub fn evaluate_password(password: &str, user_inputs: &[&str]) -> PasswordStrength {
    if password.is_empty() {
        return PasswordStrength {
            score: 0,
            label: pick("Empty", "未输入"),
            hint: None,
        };
    }
    let est = zxcvbn::zxcvbn(password, user_inputs);
    let score = match est.score() {
        zxcvbn::Score::Zero => 0,
        zxcvbn::Score::One => 1,
        zxcvbn::Score::Two => 2,
        zxcvbn::Score::Three => 3,
        zxcvbn::Score::Four => 4,
        _ => 4,
    };
    let strength_label = match score {
        0 => pick("Very weak", "非常弱"),
        1 => pick("Weak", "较弱"),
        2 => pick("Fair", "一般"),
        3 => pick("Strong", "强"),
        _ => pick("Very strong", "非常强"),
    };
    let min_str = MIN_DOC_PASSWORD.to_string();
    let hint = if password.chars().count() < MIN_DOC_PASSWORD {
        Some(fmt1(
            "Use at least {} characters",
            "建议至少 {} 位字符",
            &min_str,
        ))
    } else if score < 2 {
        est.feedback()
            .and_then(|fb| fb.warning().map(|w| w.to_string()))
            .or_else(|| {
                Some(
                    pick(
                        "Easy to guess — try a longer passphrase with varied characters",
                        "密码较容易被猜出，建议增加长度或混合大小写、数字与符号",
                    )
                    .to_string(),
                )
            })
    } else {
        None
    };
    PasswordStrength {
        score,
        label: strength_label,
        hint,
    }
}

pub fn validate_new_password(password: &str, confirm: &str, min_len: usize) -> std::result::Result<(), String> {
    if password.is_empty() {
        return Err(pick("Please enter a password", "请输入密码").to_string());
    }
    if password.chars().count() < min_len {
        let min_str = min_len.to_string();
        return Err(fmt1(
            "Password must be at least {} characters",
            "密码长度至少需要 {} 位",
            &min_str,
        ));
    }
    if password != confirm {
        return Err(pick("The two passwords do not match", "两次输入的密码不一致").to_string());
    }
    Ok(())
}

pub fn crypto_error_message(err: &CryptoError) -> String {
    match err {
        CryptoError::EmptyPassword => pick("Please enter a password", "请输入密码").to_string(),
        CryptoError::WrongPassword => {
            pick("Incorrect password. Please try again.", "密码不正确，请重新输入").to_string()
        }
        CryptoError::TamperedOrCorrupted(_) => pick(
            "Integrity check failed — this encrypted file may be corrupted or tampered with.",
            "文件校验失败，内容可能已被篡改或损坏",
        )
        .to_string(),
        CryptoError::ContextMismatch { .. } => pick(
            "Document identity mismatch — decryption refused for safety.",
            "文件身份校验不匹配，拒绝解密",
        )
        .to_string(),
        CryptoError::AlreadyEncrypted => {
            pick("This document is already encrypted", "该文档已经处于加密状态").to_string()
        }
        CryptoError::NotEncrypted => pick("This document is not encrypted", "该文档未加密").to_string(),
        CryptoError::UnsupportedVersion(v) => {
            let ver = v.to_string();
            fmt1(
                "Unsupported encryption format version (v{}). Please update Oh My Notes.",
                "不支持的加密格式版本（v{}），请升级 Oh My Notes 后重试",
                &ver,
            )
        }
        CryptoError::Locked(_) => {
            pick("Unlock with your password first", "请先输入密码解锁后再操作").to_string()
        }
        CryptoError::FolderManifestMissing(_) => pick(
            "Encrypted folder manifest (.omn-vault.json) is missing.",
            "找不到加密文件夹密钥清单（.omn-vault.json）",
        )
        .to_string(),
        CryptoError::WeakKdfParams(_) => pick(
            "Encryption KDF parameters do not meet security bounds",
            "加密参数不符合安全要求",
        )
        .to_string(),
        CryptoError::MalformedEnvelope(_) => {
            pick("Encrypted envelope is malformed or damaged", "加密文件格式无效或已损坏").to_string()
        }
        CryptoError::InvalidPath(_) => pick("Invalid target path", "目标路径无效").to_string(),
        CryptoError::Io(e) => fmt1("File I/O error: {}", "文件读写失败：{}", e),
        CryptoError::CryptoFailure(e) => {
            fmt1("Encryption operation failed: {}", "加密操作失败：{}", e)
        }
    }
}

fn strength_color(score: u8) -> Hsla {
    match score {
        0 | 1 => color::destructive(),
        2 => color::warning(),
        _ => color::success(),
    }
}

pub fn render_strength_meter(password: &str, user_inputs: &[&str]) -> AnyElement {
    let g = geo();
    let strength = evaluate_password(password, user_inputs);
    let active_color = strength_color(strength.score);
    let filled = if password.is_empty() {
        0usize
    } else {
        (strength.score as usize).clamp(1, 4)
    };
    let mut bars = div().flex_1().flex().items_center().gap(px(space::S1));
    for idx in 0..4 {
        let seg_color = if idx < filled {
            active_color
        } else {
            color::muted()
        };
        bars = bars.child(div().flex_1().h(px(4.)).rounded_full().bg(seg_color));
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(space::S1))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(space::S2))
                .child(bars)
                .child(
                    div()
                        .flex_none()
                        .text_size(px(g.text_xs))
                        .line_height(px(crate::design::text::xs_line()))
                        .text_color(if password.is_empty() {
                            color::muted_foreground()
                        } else {
                            active_color
                        })
                        .child(ui_text(SharedString::from(strength.label)).optical()),
                ),
        )
        .when_some(strength.hint, |d, hint| {
            d.child(
                div()
                    .text_size(px(g.text_xs))
                    .line_height(px(crate::design::text::xs_line()))
                    .text_color(color::muted_foreground())
                    .child(ui_para(SharedString::from(hint))),
            )
        })
        .into_any_element()
}

pub struct CryptoDialogCallbacks {
    pub on_submit: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_cancel: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_toggle_reveal: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub struct CryptoDialog {
    pub kind: CryptoDialogKind,
    pub target: CryptoTarget,
    pub current_field: Entity<TextField>,
    pub new_field: Entity<TextField>,
    pub confirm_field: Entity<TextField>,
    pub reveal: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl CryptoDialog {
    pub fn open(kind: CryptoDialogKind, target: CryptoTarget, window: &mut Window, cx: &mut App) -> Self {
        let make_field = |hint: &'static str, cx: &mut App| {
            cx.new(|cx| {
                let mut f = TextField::new(hint, cx);
                f.max_len = Some(MAX_DOC_PASSWORD);
                f.masked = true;
                f
            })
        };
        let current_field = make_field(pick("Enter current password", "输入当前密码"), cx);
        let new_field = make_field(pick("At least 8 characters", "至少 8 位密码"), cx);
        let confirm_field = make_field(pick("Re-enter password", "再次输入密码"), cx);
        let primary = match kind {
            CryptoDialogKind::SetPassword => &new_field,
            CryptoDialogKind::Unlock | CryptoDialogKind::ChangePassword | CryptoDialogKind::RemovePassword => {
                &current_field
            }
        };
        let handle = primary.focus_handle(cx);
        window.focus(&handle, cx);
        Self {
            kind,
            target,
            current_field,
            new_field,
            confirm_field,
            reveal: false,
            busy: false,
            error: None,
        }
    }

    pub fn active_fields(&self) -> Vec<Entity<TextField>> {
        match self.kind {
            CryptoDialogKind::SetPassword => vec![self.new_field.clone(), self.confirm_field.clone()],
            CryptoDialogKind::Unlock | CryptoDialogKind::RemovePassword => vec![self.current_field.clone()],
            CryptoDialogKind::ChangePassword => vec![
                self.current_field.clone(),
                self.new_field.clone(),
                self.confirm_field.clone(),
            ],
        }
    }

    pub fn toggle_reveal(&mut self, cx: &mut App) {
        self.reveal = !self.reveal;
        let masked = !self.reveal;
        for f in [&self.current_field, &self.new_field, &self.confirm_field] {
            f.update(cx, |tf, cx| {
                tf.masked = masked;
                cx.notify();
            });
        }
    }

    pub fn clear_fields(&mut self, cx: &mut App) {
        for f in [&self.current_field, &self.new_field, &self.confirm_field] {
            f.update(cx, |tf, cx| {
                tf.set_text("", cx);
            });
        }
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    pub fn validate_and_extract(&mut self, cx: &App) -> std::result::Result<CryptoSubmit, String> {
        let cur = self.current_field.read(cx).text.clone();
        let next = self.new_field.read(cx).text.clone();
        let conf = self.confirm_field.read(cx).text.clone();
        let res: std::result::Result<CryptoSubmit, String> = (|| match self.kind {
            CryptoDialogKind::SetPassword => {
                validate_new_password(&next, &conf, MIN_DOC_PASSWORD)?;
                Ok(CryptoSubmit::SetPassword {
                    target: self.target.clone(),
                    password: SecretString::new(next),
                })
            }
            CryptoDialogKind::Unlock => {
                if cur.is_empty() {
                    return Err(pick("Please enter your password", "请输入密码").to_string());
                }
                Ok(CryptoSubmit::Unlock {
                    target: self.target.clone(),
                    password: SecretString::new(cur),
                })
            }
            CryptoDialogKind::ChangePassword => {
                if cur.is_empty() {
                    return Err(pick("Please enter your current password", "请输入当前密码").to_string());
                }
                validate_new_password(&next, &conf, MIN_DOC_PASSWORD)?;
                if cur == next {
                    return Err(
                        pick(
                            "New password must differ from current password",
                            "新密码不能与当前密码相同",
                        )
                        .to_string(),
                    );
                }
                Ok(CryptoSubmit::ChangePassword {
                    target: self.target.clone(),
                    old_password: SecretString::new(cur),
                    new_password: SecretString::new(next),
                })
            }
            CryptoDialogKind::RemovePassword => {
                if cur.is_empty() {
                    return Err(
                        pick(
                            "Enter current password to remove encryption",
                            "请输入当前密码以确认取消加密",
                        )
                        .to_string(),
                    );
                }
                Ok(CryptoSubmit::RemovePassword {
                    target: self.target.clone(),
                    password: SecretString::new(cur),
                })
            }
        })();
        match &res {
            Ok(_) => self.error = None,
            Err(msg) => self.error = Some(msg.clone()),
        }
        res
    }

    pub fn render(&self, window: &Window, cx: &App, callbacks: CryptoDialogCallbacks) -> AnyElement {
        let g = geo();
        let name = self.target.display_name();
        let is_folder = self.target.is_folder();
        let (title, description, submit_label, busy_label) = match self.kind {
            CryptoDialogKind::SetPassword => (
                if is_folder {
                    pick("Encrypt Folder", "加密文件夹")
                } else {
                    pick("Encrypt Document", "加密文档")
                },
                if is_folder {
                    fmt1(
                        "Set a password for folder “{}”. All notes inside—including new notes—will be encrypted with XChaCha20-Poly1305 and hidden from search and previews while locked.",
                        "为文件夹「{}」设置密码。文件夹内所有笔记及后续新建笔记都会使用 XChaCha20-Poly1305 加密存储，锁定时不会出现在搜索与预览中。",
                        name,
                    )
                } else {
                    fmt1(
                        "Set an encryption password for “{}”. Content cannot be recovered if the password is lost.",
                        "为「{}」设置加密密码。忘记密码将无法恢复内容，请妥善保管。",
                        name,
                    )
                },
                pick("Encrypt", "设置密码并加密"),
                pick("Encrypting…", "正在加密…"),
            ),
            CryptoDialogKind::Unlock => (
                if is_folder {
                    pick("Unlock Encrypted Folder", "解锁加密文件夹")
                } else {
                    pick("Unlock Encrypted Document", "解锁加密文档")
                },
                fmt1(
                    "Enter the password to unlock “{}” for this session.",
                    "输入密码以在本次会话中解锁「{}」。",
                    name,
                ),
                pick("Unlock", "解锁"),
                pick("Verifying password…", "正在验证密码…"),
            ),
            CryptoDialogKind::ChangePassword => (
                pick("Change Encryption Password", "修改加密密码"),
                fmt1(
                    "Verify your current password to re-encrypt “{}” with a new password.",
                    "验证当前密码后，为「{}」重新加密并更新密码。",
                    name,
                ),
                pick("Update Password", "更新密码"),
                pick("Updating password…", "正在更新密码…"),
            ),
            CryptoDialogKind::RemovePassword => (
                pick("Remove Encryption", "取消加密"),
                fmt1(
                    "Enter the current password to permanently decrypt “{}” back to plaintext on disk.",
                    "输入当前密码后，「{}」将以明文写回磁盘，不再受密码保护。",
                    name,
                ),
                pick("Decrypt Permanently", "永久解密"),
                pick("Decrypting…", "正在解密…"),
            ),
        };

        let invalid = self.error.is_some();
        let reveal = self.reveal;
        let on_toggle = callbacks.on_toggle_reveal.clone();
        let pw_field = |id: &'static str, field_label: &'static str, entity: &Entity<TextField>, with_eye: bool| {
            let focused = entity.read(cx).is_focused(window);
            let on_eye = on_toggle.clone();
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(space::S1))
                .child(Label::new(label(field_label)))
                .child(
                    Field::new(id)
                        .focused(focused)
                        .invalid(invalid)
                        .child(div().flex_1().min_w_0().child(entity.clone()))
                        .when(with_eye, |f| {
                            f.child(
                                Button::ghost((id, 1usize))
                                    .sized(ButtonSize::Xs)
                                    .icon(if reveal { "eye" } else { "eye-open" })
                                    .tip_label(
                                        if reveal {
                                            pick("Hide password", "隐藏密码")
                                        } else {
                                            pick("Show password", "显示密码")
                                        }
                                        .to_string(),
                                        TipSide::Below,
                                    )
                                    .on_click(move |_, window, cx| on_eye(window, cx)),
                            )
                        }),
                )
        };

        let mut body = div().w_full().flex().flex_col().gap(px(space::S3));
        match self.kind {
            CryptoDialogKind::SetPassword => {
                let pw_text = self.new_field.read(cx).text.clone();
                body = body
                    .child(pw_field(
                        "crypto-new-pw",
                        pick("Password", "设置密码"),
                        &self.new_field,
                        true,
                    ))
                    .child(render_strength_meter(&pw_text, &[name]))
                    .child(pw_field(
                        "crypto-confirm-pw",
                        pick("Confirm password", "确认密码"),
                        &self.confirm_field,
                        false,
                    ));
            }
            CryptoDialogKind::Unlock => {
                body = body.child(pw_field(
                    "crypto-unlock-pw",
                    pick("Password", "密码"),
                    &self.current_field,
                    true,
                ));
            }
            CryptoDialogKind::ChangePassword => {
                let pw_text = self.new_field.read(cx).text.clone();
                body = body
                    .child(pw_field(
                        "crypto-old-pw",
                        pick("Current password", "当前密码"),
                        &self.current_field,
                        true,
                    ))
                    .child(pw_field(
                        "crypto-next-pw",
                        pick("New password", "新密码"),
                        &self.new_field,
                        false,
                    ))
                    .child(render_strength_meter(&pw_text, &[name]))
                    .child(pw_field(
                        "crypto-next-confirm",
                        pick("Confirm new password", "确认新密码"),
                        &self.confirm_field,
                        false,
                    ));
            }
            CryptoDialogKind::RemovePassword => {
                body = body.child(pw_field(
                    "crypto-remove-pw",
                    pick("Current password", "当前密码"),
                    &self.current_field,
                    true,
                ));
            }
        }

        if self.busy {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::S2))
                    .text_size(px(g.text))
                    .text_color(color::muted_foreground())
                    .child(Spinner::new(14.).id("crypto-dialog-busy"))
                    .child(ui_text(SharedString::from(busy_label))),
            );
        }
        if let Some(err) = &self.error {
            body = body.child(
                div()
                    .text_size(px(g.text_xs))
                    .line_height(px(crate::design::text::xs_line()))
                    .text_color(color::destructive())
                    .child(ui_para(SharedString::from(err.clone()))),
            );
        }

        let on_cancel_close = callbacks.on_cancel.clone();
        let on_cancel_btn = callbacks.on_cancel.clone();
        let on_submit_btn = callbacks.on_submit.clone();
        let submit_button = if self.kind == CryptoDialogKind::RemovePassword {
            Button::destructive("crypto-dialog-submit")
        } else {
            Button::primary("crypto-dialog-submit")
        }
        .label(label(submit_label))
        .disabled(self.busy)
        .on_click(move |_, window, cx| on_submit_btn(window, cx));

        let dialog = Dialog::new("crypto-password-dialog")
            .w(px(460.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(move |_, window, cx| on_cancel_close(window, cx))
            .title(title)
            .description(description)
            .child(body)
            .footer(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(space::S2))
                    .child(
                        Button::outline("crypto-dialog-cancel")
                            .label(label(pick("Cancel", "取消")))
                            .disabled(self.busy)
                            .on_click(move |_, window, cx| on_cancel_btn(window, cx)),
                    )
                    .child(submit_button),
            );
        scrim().child(dialog).into_any_element()
    }
}

pub struct LockedDocScreen {
    pub target: CryptoTarget,
    pub password_field: Entity<TextField>,
    pub reveal: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub in_encrypted_folder: bool,
    pub folder_name: Option<String>,
}

impl LockedDocScreen {
    pub fn new(
        target: CryptoTarget,
        in_encrypted_folder: bool,
        folder_name: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let placeholder = if in_encrypted_folder {
            pick("Enter folder password to unlock", "输入文件夹密码解锁")
        } else {
            pick("Enter document password to unlock", "输入文档密码解锁")
        };
        let password_field = cx.new(|cx| {
            let mut f = TextField::new(placeholder, cx);
            f.max_len = Some(MAX_DOC_PASSWORD);
            f.masked = true;
            f
        });
        let handle = password_field.focus_handle(cx);
        window.focus(&handle, cx);
        Self {
            target,
            password_field,
            reveal: false,
            busy: false,
            error: None,
            in_encrypted_folder,
            folder_name,
        }
    }

    pub fn toggle_reveal(&mut self, cx: &mut App) {
        self.reveal = !self.reveal;
        let masked = !self.reveal;
        self.password_field.update(cx, |tf, cx| {
            tf.masked = masked;
            cx.notify();
        });
    }

    pub fn clear_password(&mut self, cx: &mut App) {
        self.password_field.update(cx, |tf, cx| {
            tf.set_text("", cx);
        });
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.error = error;
    }

    pub fn take_password(&mut self, cx: &App) -> std::result::Result<SecretString, String> {
        let text = self.password_field.read(cx).text.clone();
        if text.is_empty() {
            let msg = pick("Please enter your password", "请输入密码").to_string();
            self.error = Some(msg.clone());
            return Err(msg);
        }
        self.error = None;
        Ok(SecretString::new(text))
    }

    pub fn render(
        &self,
        window: &Window,
        cx: &App,
        on_submit: impl Fn(&mut Window, &mut App) + 'static,
        on_toggle_reveal: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let g = geo();
        let name = self.target.display_name();
        let subtitle = if self.in_encrypted_folder {
            match &self.folder_name {
                Some(folder) if !folder.is_empty() => fmt1(
                    "This document belongs to encrypted folder “{}”. Enter the password to view and edit.",
                    "此文档位于加密文件夹「{}」中。输入密码解锁后即可阅读与编辑。",
                    folder,
                ),
                _ => pick(
                    "This document belongs to an encrypted folder. Enter the password to view and edit.",
                    "此文档位于加密文件夹中。输入密码解锁后即可阅读与编辑。",
                )
                .to_string(),
            }
        } else {
            pick(
                "This document is password-encrypted and excluded from search and previews while locked.",
                "此文档受端到端密码加密保护，锁定时不会出现在搜索结果或预览中。",
            )
            .to_string()
        };

        let focused = self.password_field.read(cx).is_focused(window);
        let invalid = self.error.is_some();
        let reveal = self.reveal;

        div()
            .id("locked-doc-placeholder")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(space::S8))
            .font_family(crate::theme::ui_family())
            .child(
                div()
                    .w(px(380.))
                    .max_w_full()
                    .p(px(space::S6))
                    .rounded(px(g.card_r))
                    .bg(color::card())
                    .border_1()
                    .border_color(color::border())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(space::S4))
                    .child(
                        div()
                            .size(px(48.))
                            .rounded_full()
                            .bg(color::muted())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("lock", 22., color::foreground())),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(space::S1))
                            .child(
                                div()
                                    .text_size(px(g.text + 3.))
                                    .line_height(px(g.text + 9.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color::foreground())
                                    .text_center()
                                    .child(ui_para(SharedString::from(name.to_string()))),
                            )
                            .child(
                                div()
                                    .text_size(px(g.text_xs))
                                    .line_height(px(crate::design::text::secondary_line()))
                                    .text_color(color::muted_foreground())
                                    .text_center()
                                    .child(ui_para(SharedString::from(subtitle))),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(space::S2))
                            .child(
                                Field::new("locked-doc-pw")
                                    .focused(focused)
                                    .invalid(invalid)
                                    .child(div().flex_1().min_w_0().child(self.password_field.clone()))
                                    .child(
                                        Button::ghost("locked-doc-pw-eye")
                                            .sized(ButtonSize::Xs)
                                            .icon(if reveal { "eye" } else { "eye-open" })
                                            .tip_label(
                                                if reveal {
                                                    pick("Hide password", "隐藏密码")
                                                } else {
                                                    pick("Show password", "显示密码")
                                                }
                                                .to_string(),
                                                TipSide::Below,
                                            )
                                            .on_click(move |_, window, cx| on_toggle_reveal(window, cx)),
                                    ),
                            )
                            .when(self.busy, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(space::S2))
                                        .text_size(px(g.text_xs))
                                        .text_color(color::muted_foreground())
                                        .child(Spinner::new(14.).id("locked-doc-busy"))
                                        .child(ui_text(SharedString::from(pick(
                                            "Decrypting…",
                                            "正在解密…",
                                        )))),
                                )
                            })
                            .when_some(self.error.clone(), |d, err| {
                                d.child(
                                    div()
                                        .text_size(px(g.text_xs))
                                        .line_height(px(crate::design::text::xs_line()))
                                        .text_color(color::destructive())
                                        .text_center()
                                        .child(ui_para(SharedString::from(err))),
                                )
                            })
                            .child(
                                Button::primary("locked-doc-unlock-btn")
                                    .w_full()
                                    .icon("lock-open")
                                    .label(label(pick("Unlock Document", "解锁文档")))
                                    .disabled(self.busy)
                                    .on_click(move |_, window, cx| on_submit(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

pub fn render_encrypted_badge(
    unlocked: bool,
    on_lock_now: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
) -> AnyElement {
    let (ic, tip_text) = if unlocked {
        (
            "lock-open",
            pick("Unlocked — click to lock now", "已解密 · 点击立即锁定"),
        )
    } else {
        ("lock", pick("Encrypted document", "加密文档"))
    };
    let mut btn = Button::ghost("doc-crypto-badge")
        .sized(ButtonSize::Xs)
        .icon(ic)
        .tip_label(tip_text.to_string(), TipSide::Below);
    if let Some(f) = on_lock_now {
        btn = btn.on_click(move |ev, window, cx| f(ev, window, cx));
    }
    btn.into_any_element()
}

pub fn build_encrypt_menu_items(
    is_folder: bool,
    encrypted: bool,
    unlocked: bool,
    on_encrypt: impl Fn(&mut Window, &mut App) + 'static,
    on_unlock: impl Fn(&mut Window, &mut App) + 'static,
    on_lock_now: impl Fn(&mut Window, &mut App) + 'static,
    on_change_password: impl Fn(&mut Window, &mut App) + 'static,
    on_remove_password: impl Fn(&mut Window, &mut App) + 'static,
) -> Vec<MenuItem> {
    if !encrypted {
        return vec![
            MenuItem::new("crypto-encrypt")
                .icon("lock")
                .label(label(if is_folder {
                    pick("Encrypt Folder with Password…", "密码加密文件夹…")
                } else {
                    pick("Encrypt Document with Password…", "密码加密文档…")
                }))
                .on_click(move |_, window, cx| on_encrypt(window, cx)),
        ];
    }
    if !unlocked {
        return vec![
            MenuItem::new("crypto-unlock")
                .icon("lock-open")
                .label(label(pick("Unlock with Password…", "输入密码解锁…")))
                .on_click(move |_, window, cx| on_unlock(window, cx)),
        ];
    }
    vec![
        MenuItem::new("crypto-lock-now")
            .icon("lock")
            .label(label(pick("Lock Now", "立即锁定")))
            .on_click(move |_, window, cx| on_lock_now(window, cx)),
        MenuItem::new("crypto-change-pw")
            .icon("lock")
            .label(label(pick("Change Password…", "修改加密密码…")))
            .on_click(move |_, window, cx| on_change_password(window, cx)),
        MenuItem::new("crypto-remove-pw")
            .icon("lock-open")
            .destructive(true)
            .label(label(pick("Remove Encryption…", "取消密码加密…")))
            .on_click(move |_, window, cx| on_remove_password(window, cx)),
    ]
}

pub fn render_idle_lock_hint(minutes: Option<u64>) -> AnyElement {
    let g = geo();
    let text = match minutes {
        Some(m) if m > 0 => {
            let mins = m.to_string();
            fmt1(
                "Auto-locks and wipes memory keys after {} min idle",
                "空闲 {} 分钟后自动锁定并清空内存密钥",
                &mins,
            )
        }
        _ => pick(
            "Key stays in memory for this session only and is zeroized on lock or quit",
            "仅在本次会话中缓存密钥，关闭应用或点击立即锁定时自动清零",
        )
        .to_string(),
    };
    div()
        .w_full()
        .px(px(space::S3))
        .py(px(space::S2))
        .rounded(px(R))
        .bg(color::muted_half())
        .text_size(px(g.text_xs))
        .line_height(px(crate::design::text::xs_line()))
        .text_color(color::muted_foreground())
        .child(ui_para(SharedString::from(text)))
        .into_any_element()
}

pub const INTEGRATION_HOOKS: &str = "\
Wave 2 UI Integration Hooks for F10 (src/crypto_ui.rs):
1. src/main.rs: keep `mod crypto_ui;` (remove #[allow(dead_code)] once wired)
2. src/app.rs:
   - Store `crypto_keys: fdl_core::doc_crypto::SessionKeyCache`, `crypto_dialog: Option<crypto_ui::CryptoDialog>`, and `locked_screen: Option<crypto_ui::LockedDocScreen>` on `Workspace`.
   - Subscribe to `TextFieldEvent::Submit` / `Cancel` / `Changed` on `dialog.active_fields()` and `screen.password_field`.
   - When opening an encrypted locked doc, instantiate `LockedDocScreen::new(...)` and render it in the editor pane instead of `Editor`.
   - When `crypto_dialog` is `Some`, render `dialog.render(window, cx, ...)` on top of Workspace.
   - Render `crypto_ui::render_encrypted_badge` beside the title for unlocked encrypted documents (1-click Lock Now).
3. src/docmenu.rs & src/sidebar.rs:
   - Append `crypto_ui::build_encrypt_menu_items(...)` to document '...' and folder context menus.
4. src/l10n/*.rs: add translations for F10 UI strings and switch `pick`/`fmt1` to `tr`/`localized_format!`.
";

#[cfg(test)]
mod tests {
    use super::{MIN_DOC_PASSWORD, crypto_error_message, evaluate_password, validate_new_password};
    use fdl_core::doc_crypto::CryptoError;

    #[test]
    fn zxcvbn_strength_meter_scores_weak_and_strong_passwords() {
        let empty = evaluate_password("", &[]);
        assert_eq!(empty.score, 0);

        let weak = evaluate_password("123456", &[]);
        assert!(weak.score <= 1);
        assert!(weak.hint.is_some());

        let strong = evaluate_password("correct-horse-battery-staple-99!", &["Diary"]);
        assert!(strong.score >= 3);
        assert!(strong.hint.is_none());
    }

    #[test]
    fn password_validation_checks_length_and_confirmation() {
        assert!(validate_new_password("", "", MIN_DOC_PASSWORD).is_err());
        assert!(validate_new_password("short", "short", MIN_DOC_PASSWORD).is_err());
        assert!(validate_new_password("longpassword1", "longpassword2", MIN_DOC_PASSWORD).is_err());
        assert!(validate_new_password("longpassword1", "longpassword1", MIN_DOC_PASSWORD).is_ok());
    }

    #[test]
    fn crypto_error_messages_cover_all_variants() {
        let cases = [
            CryptoError::EmptyPassword,
            CryptoError::WeakKdfParams("m".into()),
            CryptoError::NotEncrypted,
            CryptoError::AlreadyEncrypted,
            CryptoError::UnsupportedVersion(9),
            CryptoError::MalformedEnvelope("bad".into()),
            CryptoError::WrongPassword,
            CryptoError::TamperedOrCorrupted("tag".into()),
            CryptoError::ContextMismatch { expected: "a".into(), actual: "b".into() },
            CryptoError::Locked("doc1".into()),
            CryptoError::FolderManifestMissing(std::path::PathBuf::from("/tmp/.omn-vault.json")),
            CryptoError::InvalidPath("../x".into()),
            CryptoError::Io("eperm".into()),
            CryptoError::CryptoFailure("rng".into()),
        ];
        for err in cases {
            assert!(!crypto_error_message(&err).is_empty(), "missing message for {err:?}");
        }
    }
}
