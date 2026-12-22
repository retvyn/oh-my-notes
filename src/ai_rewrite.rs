use crate::design::{
    Align, Badge, Button, ButtonSize, Card, Field, FieldSize, Item, Notice, Pointer, Popover, Segment, Segmented,
    Separator, Spinner, Switch, alpha, color, geo, hang, icon, space,
};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{Lang, lang};
use fdl_core::ai_rewrite::{
    CancelToken, DiffSeg, RewriteAction, RewriteRequest, RewriteTarget, StreamEvent, apply_insert_below, apply_replace,
    capture_target, diff_stats, inline_diff, spawn_rewrite, validate_endpoint_url,
};
pub use fdl_core::ai_rewrite::{AiConfig, AiConfigStore, AiProfile, AiProtocol};
use fdl_core::editor::core::Core;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

const POPOVER_W: f32 = 460.;
const POPOVER_EST_H: f32 = 360.;
const PREVIEW_MAX_H: f32 = 220.;
const POLL_INTERVAL_MS: u64 = 16;

fn loc(en: &'static str, zh: &'static str) -> &'static str {
    match lang() {
        Lang::Zh => zh,
        Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    }
}

fn action_label(action: &RewriteAction) -> &'static str {
    loc(action.label_en(), action.label_zh())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffRunKind {
    Delete,
    Insert,
}

pub fn build_diff_runs(segs: &[DiffSeg]) -> (String, Vec<(Range<usize>, DiffRunKind)>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    for seg in segs {
        let start = text.len();
        match seg {
            DiffSeg::Equal(s) => text.push_str(s),
            DiffSeg::Delete(s) => {
                text.push_str(s);
                if text.len() > start {
                    runs.push((start..text.len(), DiffRunKind::Delete));
                }
            }
            DiffSeg::Insert(s) => {
                text.push_str(s);
                if text.len() > start {
                    runs.push((start..text.len(), DiffRunKind::Insert));
                }
            }
        }
    }
    (text, runs)
}

fn diff_styled_text(segs: &[DiffSeg]) -> StyledText {
    let (text, runs) = build_diff_runs(segs);
    if text.is_empty() {
        return StyledText::new(" ");
    }
    let dark = crate::theme::dark();
    let del_fg = color::destructive();
    let del_bg = color::destructive_soft();
    let ins_fg = color::success();
    let ins_bg = alpha(ins_fg, if dark { 0.22 } else { 0.14 });
    let highlights: Vec<(Range<usize>, HighlightStyle)> = runs
        .into_iter()
        .map(|(range, kind)| {
            let style = match kind {
                DiffRunKind::Delete => HighlightStyle {
                    color: Some(del_fg),
                    background_color: Some(del_bg),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(del_fg),
                    }),
                    ..Default::default()
                },
                DiffRunKind::Insert => HighlightStyle {
                    color: Some(ins_fg),
                    background_color: Some(ins_bg),
                    ..Default::default()
                },
            };
            (range, style)
        })
        .collect();
    StyledText::new(text).with_highlights(highlights)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RewritePhase {
    Idle,
    Streaming,
    Ready,
    Error(String),
    Unconfigured,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiRewriteEvent {
    Accept { target: RewriteTarget, text: String },
    InsertBelow { target: RewriteTarget, text: String },
    Copied,
    OpenSettings,
    Closed,
}

pub fn apply_event_to_core(core: &mut Core, event: &AiRewriteEvent) -> bool {
    match event {
        AiRewriteEvent::Accept { target, text } => apply_replace(core, target, text),
        AiRewriteEvent::InsertBelow { target, text } => apply_insert_below(core, target, text),
        AiRewriteEvent::Copied | AiRewriteEvent::OpenSettings | AiRewriteEvent::Closed => false,
    }
}

pub struct AiRewritePopover {
    focus: FocusHandle,
    open: bool,
    target: Option<RewriteTarget>,
    anchor: Option<Bounds<Pixels>>,
    instruction_field: Entity<TextField>,
    _subs: Vec<Subscription>,
    store: AiConfigStore,
    config: AiConfig,
    active_action: Option<RewriteAction>,
    phase: RewritePhase,
    stream_error: Option<String>,
    proposal: String,
    diff_mode: bool,
    diff_segs: Vec<DiffSeg>,
    cancel: Option<CancelToken>,
    poll_task: Option<Task<()>>,
    preview_scroll: ScrollHandle,
    copied_at: Option<web_time::Instant>,
}

impl EventEmitter<AiRewriteEvent> for AiRewritePopover {}

impl Focusable for AiRewritePopover {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for AiRewritePopover {
    fn drop(&mut self) {
        self.abort_stream();
    }
}

impl AiRewritePopover {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = AiConfigStore::default_store();
        let config = store.load();
        let instruction_field = cx.new(|cx| {
            TextField::new(
                loc(
                    "Enter instruction and press Enter...",
                    "输入改写指令按 Enter，或点击上方预设…",
                ),
                cx,
            )
        });
        let sub = cx.subscribe(&instruction_field, |this, field, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Submit => {
                let text = field.read(cx).text.trim().to_string();
                if !text.is_empty() {
                    this.run_action(RewriteAction::Custom(text), cx);
                } else if this.phase == RewritePhase::Ready && !this.proposal.is_empty() {
                    this.accept(cx);
                }
            }
            TextFieldEvent::Cancel => {
                this.close(cx);
            }
            _ => cx.notify(),
        });
        AiRewritePopover {
            focus: cx.focus_handle(),
            open: false,
            target: None,
            anchor: None,
            instruction_field,
            _subs: vec![sub],
            store,
            config,
            active_action: None,
            phase: RewritePhase::Idle,
            stream_error: None,
            proposal: String::new(),
            diff_mode: true,
            diff_segs: Vec::new(),
            cancel: None,
            poll_task: None,
            preview_scroll: ScrollHandle::new(),
            copied_at: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_streaming(&self) -> bool {
        self.phase == RewritePhase::Streaming
    }

    pub fn anchor_bounds(&self) -> Option<Bounds<Pixels>> {
        self.anchor
    }

    pub fn open_for_core(
        &mut self,
        core: &Core,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = capture_target(core) else {
            return false;
        };
        self.open_with_target(target, anchor, window, cx);
        true
    }

    pub fn open_with_target(
        &mut self,
        target: RewriteTarget,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.abort_stream();
        self.config = self.store.load();
        self.target = Some(target);
        self.anchor = Some(anchor);
        self.active_action = None;
        self.stream_error = None;
        self.proposal.clear();
        self.diff_segs.clear();
        self.copied_at = None;
        self.phase = if self.config.is_ready() {
            RewritePhase::Idle
        } else {
            RewritePhase::Unconfigured
        };
        self.open = true;
        let placeholder = loc(
            "Enter instruction and press Enter...",
            "输入改写指令按 Enter，或点击上方预设…",
        );
        self.instruction_field.update(cx, |f, cx| {
            f.set_placeholder(placeholder, cx);
            f.set_text("", cx);
        });
        let field_focus = self.instruction_field.focus_handle(cx);
        window.focus(&field_focus, cx);
        cx.notify();
    }

    pub fn abort_stream(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.store(true, Ordering::Relaxed);
        }
        self.poll_task = None;
    }

    pub fn stop_streaming(&mut self, cx: &mut Context<Self>) {
        self.abort_stream();
        if self.phase == RewritePhase::Streaming {
            self.phase = if self.proposal.is_empty() {
                RewritePhase::Idle
            } else {
                RewritePhase::Ready
            };
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.abort_stream();
        if !self.open {
            return;
        }
        self.open = false;
        self.target = None;
        self.anchor = None;
        self.copied_at = None;
        cx.emit(AiRewriteEvent::Closed);
        cx.notify();
    }

    pub fn run_action(&mut self, action: RewriteAction, cx: &mut Context<Self>) {
        self.abort_stream();
        self.config = self.store.load();
        if !self.config.is_ready() {
            self.phase = RewritePhase::Unconfigured;
            cx.notify();
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let mut req = RewriteRequest::new(target.original_text.clone(), action.clone());
        req.context_before = target.context_before.clone();
        req.context_after = target.context_after.clone();
        req.preserve_markdown = true;

        self.active_action = Some(action);
        self.stream_error = None;
        self.proposal.clear();
        self.diff_segs.clear();
        self.copied_at = None;
        self.phase = RewritePhase::Streaming;

        let (rx, token) = spawn_rewrite(self.config.clone(), req);
        self.cancel = Some(token);
        let original = target.original_text;

        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let mut batch = Vec::new();
                let mut terminal = None;
                loop {
                    match rx.try_recv() {
                        Ok(StreamEvent::Delta(chunk)) => batch.push(chunk),
                        Ok(StreamEvent::Done { full_text }) => {
                            terminal = Some(StreamEvent::Done { full_text });
                            break;
                        }
                        Ok(StreamEvent::Cancelled) => {
                            terminal = Some(StreamEvent::Cancelled);
                            break;
                        }
                        Ok(StreamEvent::Error(err)) => {
                            terminal = Some(StreamEvent::Error(err));
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            terminal = Some(StreamEvent::Cancelled);
                            break;
                        }
                    }
                }
                if !batch.is_empty() || terminal.is_some() {
                    let orig_ref = original.clone();
                    let finished = terminal.is_some();
                    let ok = this.update(cx, |me, cx| {
                        for chunk in batch {
                            me.proposal.push_str(&chunk);
                        }
                        match terminal {
                            Some(StreamEvent::Done { full_text }) => {
                                me.proposal = full_text;
                                me.diff_segs = inline_diff(&orig_ref, &me.proposal);
                                me.phase = RewritePhase::Ready;
                                me.cancel = None;
                                me.poll_task = None;
                            }
                            Some(StreamEvent::Cancelled) => {
                                me.diff_segs = inline_diff(&orig_ref, &me.proposal);
                                me.phase = if me.proposal.is_empty() {
                                    RewritePhase::Idle
                                } else {
                                    RewritePhase::Ready
                                };
                                me.cancel = None;
                                me.poll_task = None;
                            }
                            Some(StreamEvent::Error(err)) => {
                                if me.proposal.trim().is_empty() {
                                    me.phase = RewritePhase::Error(err.to_string());
                                } else {
                                    me.diff_segs = inline_diff(&orig_ref, &me.proposal);
                                    me.stream_error = Some(err.to_string());
                                    me.phase = RewritePhase::Ready;
                                }
                                me.cancel = None;
                                me.poll_task = None;
                            }
                            _ => {
                                me.diff_segs = inline_diff(&orig_ref, &me.proposal);
                            }
                        }
                        cx.notify();
                    });
                    if ok.is_err() || finished {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_millis(POLL_INTERVAL_MS))
                    .await;
            }
        }));
        cx.notify();
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = self.active_action.clone() {
            self.run_action(action, cx);
            return;
        }
        let custom = self.instruction_field.read(cx).text.trim().to_string();
        if !custom.is_empty() {
            self.run_action(RewriteAction::Custom(custom), cx);
        }
    }

    pub fn accept(&mut self, cx: &mut Context<Self>) {
        if self.proposal.is_empty() || self.is_streaming() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let text = self.proposal.clone();
        self.abort_stream();
        self.open = false;
        self.target = None;
        self.anchor = None;
        cx.emit(AiRewriteEvent::Accept { target, text });
        cx.notify();
    }

    pub fn insert_below(&mut self, cx: &mut Context<Self>) {
        if self.proposal.is_empty() || self.is_streaming() {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let text = self.proposal.clone();
        self.abort_stream();
        self.open = false;
        self.target = None;
        self.anchor = None;
        cx.emit(AiRewriteEvent::InsertBelow { target, text });
        cx.notify();
    }

    pub fn copy_proposal(&mut self, cx: &mut Context<Self>) {
        if self.proposal.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.proposal.clone()));
        self.copied_at = Some(web_time::Instant::now());
        cx.emit(AiRewriteEvent::Copied);
        cx.notify();
    }

    pub fn render_anchored(&self, entity: &Entity<Self>, rel_anchor: Bounds<Pixels>) -> Option<AnyElement> {
        if !self.open {
            return None;
        }
        let (pos, corner) = hang(rel_anchor, Align::Start, Some(POPOVER_EST_H));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(pos)
                            .anchor(corner)
                            .snap_to_window_with_margin(crate::design::menu::margin())
                            .child(entity.clone()),
                    )
                    .with_priority(2),
                )
                .into_any_element(),
        )
    }

    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let g = geo();
        let model_badge = self.config.active_profile().map(|p| p.model.clone());
        let streaming = self.is_streaming();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(space::S2))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::S2))
                    .min_w_0()
                    .child(icon("sparkles", 15., color::foreground()))
                    .child(
                        div()
                            .text_size(px(g.text))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color::foreground())
                            .child(loc("AI Rewrite", "AI 原地改写")),
                    )
                    .when_some(model_badge, |d, m| d.child(Badge::new(m)))
                    .when(streaming, |d| d.child(Spinner::new(14.))),
            )
            .child(
                Button::ghost("ai-rewrite-close")
                    .sized(ButtonSize::Xs)
                    .icon("x")
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
    }

    fn render_presets(&self, cx: &mut Context<Self>) -> Div {
        let presets = RewriteAction::quick_presets();
        let streaming = self.is_streaming();
        let unconfigured = self.phase == RewritePhase::Unconfigured;
        let mut row = div().w_full().flex().flex_wrap().gap(px(6.));
        for (idx, preset) in presets.into_iter().enumerate() {
            let active = self.active_action.as_ref() == Some(&preset);
            let label = action_label(&preset);
            let run_preset = preset.clone();
            row = row.child(
                Button::outline(("ai-preset", idx))
                    .sized(ButtonSize::Xs)
                    .selected(active)
                    .disabled(streaming || unconfigured)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_action(run_preset.clone(), cx);
                    })),
            );
        }
        row
    }

    fn render_prompt_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let focused = self.instruction_field.read(cx).is_focused(window);
        let streaming = self.is_streaming();
        let unconfigured = self.phase == RewritePhase::Unconfigured;
        let has_input = !self.instruction_field.read(cx).text.trim().is_empty();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(space::S2))
            .child(
                Field::new("ai-rewrite-input")
                    .sized(FieldSize::Sm)
                    .focused(focused)
                    .flex_1()
                    .min_w_0()
                    .child(self.instruction_field.clone()),
            )
            .when(streaming, |d| {
                d.child(
                    Button::destructive("ai-rewrite-stop")
                        .sized(ButtonSize::Sm)
                        .label(loc("Stop", "停止"))
                        .on_click(cx.listener(|this, _, _, cx| this.stop_streaming(cx))),
                )
            })
            .when(!streaming, |d| {
                d.child(
                    Button::primary("ai-rewrite-run")
                        .sized(ButtonSize::Sm)
                        .disabled(!has_input || unconfigured)
                        .label(loc("Run", "生成"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let prompt = this.instruction_field.read(cx).text.trim().to_string();
                            if !prompt.is_empty() {
                                this.run_action(RewriteAction::Custom(prompt), cx);
                            }
                        })),
                )
            })
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let g = geo();
        match &self.phase {
            RewritePhase::Idle => None,
            RewritePhase::Unconfigured => Some(
                Notice::new(loc(
                    "AI Rewrite is opt-in and disabled by default. Enable it and configure a provider (OpenAI, Anthropic, Gemini, or local Ollama/LM Studio) in Settings.",
                    "AI 改写默认关闭且严格按需触发。请在设置中启用并配置服务商（OpenAI、Anthropic、Gemini 或本地 Ollama / LM Studio）。",
                ))
                .title(loc("AI provider not configured", "尚未配置 AI 服务商"))
                .action(
                    Button::primary("ai-open-settings")
                        .sized(ButtonSize::Sm)
                        .icon("settings-gear")
                        .label(loc("Open AI Settings", "前往 AI 设置"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close(cx);
                            cx.emit(AiRewriteEvent::OpenSettings);
                        })),
                )
                .into_any_element(),
            ),
            RewritePhase::Error(msg) => Some(
                div()
                    .w_full()
                    .p(px(space::S3))
                    .rounded(px(g.field_r))
                    .bg(color::destructive_soft())
                    .border_1()
                    .border_color(alpha(color::destructive(), 0.35))
                    .flex()
                    .flex_col()
                    .gap(px(space::S2))
                    .child(
                        div()
                            .text_size(px(g.text_xs))
                            .line_height(px(g.text_xs * 1.5))
                            .text_color(color::destructive())
                            .child(msg.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(space::S2))
                            .child(
                                Button::outline("ai-err-retry")
                                    .sized(ButtonSize::Xs)
                                    .icon("sync-ring")
                                    .label(loc("Retry", "重试"))
                                    .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                            )
                            .child(
                                Button::ghost("ai-err-settings")
                                    .sized(ButtonSize::Xs)
                                    .icon("settings-gear")
                                    .label(loc("Settings", "设置"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close(cx);
                                        cx.emit(AiRewriteEvent::OpenSettings);
                                    })),
                            ),
                    )
                    .into_any_element(),
            ),
            RewritePhase::Streaming | RewritePhase::Ready => {
                let stats = diff_stats(&self.diff_segs);
                let streaming = self.is_streaming();
                let body = if self.proposal.is_empty() && streaming {
                    div()
                        .text_size(px(g.text_xs))
                        .text_color(color::muted_foreground())
                        .child(loc("Streaming response...", "正在流式生成…"))
                        .into_any_element()
                } else if self.diff_mode {
                    div()
                        .text_size(px(g.text))
                        .line_height(px(g.text * 1.55))
                        .text_color(color::foreground())
                        .child(diff_styled_text(&self.diff_segs))
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(g.text))
                        .line_height(px(g.text * 1.55))
                        .text_color(color::foreground())
                        .child(self.proposal.clone())
                        .into_any_element()
                };

                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(space::S2))
                        .when_some(self.stream_error.clone(), |d, err| {
                            d.child(
                                div()
                                    .w_full()
                                    .px(px(space::S2))
                                    .py(px(6.))
                                    .rounded(px(g.field_r))
                                    .bg(color::destructive_soft())
                                    .border_1()
                                    .border_color(alpha(color::destructive(), 0.35))
                                    .text_size(px(g.text_xs))
                                    .text_color(color::destructive())
                                    .child(crate::localized_format!(
                                        "流式生成中断（已保留部分结果）：{}",
                                        "Stream interrupted (partial result kept): {}",
                                        err
                                    )),
                            )
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(space::S2))
                                .child(
                                    Segmented::new()
                                        .named("ai-preview-mode")
                                        .h(px(28.))
                                        .child(
                                            Segment::new("ai-mode-diff", loc("Diff view", "差异对比"))
                                                .selected(self.diff_mode)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.diff_mode = true;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Segment::new("ai-mode-clean", loc("Clean preview", "纯净预览"))
                                                .selected(!self.diff_mode)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.diff_mode = false;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .text_size(px(g.text_xs))
                                        .when(stats.inserted_chars > 0, |d| {
                                            d.child(
                                                div()
                                                    .text_color(color::success())
                                                    .child(format!("+{}", stats.inserted_chars)),
                                            )
                                        })
                                        .when(stats.deleted_chars > 0, |d| {
                                            d.child(
                                                div()
                                                    .text_color(color::destructive())
                                                    .child(format!("-{}", stats.deleted_chars)),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .rounded(px(g.field_r))
                                .border_1()
                                .border_color(color::border())
                                .bg(color::field())
                                .child(
                                    div()
                                        .id("ai-preview-scroll")
                                        .w_full()
                                        .max_h(px(PREVIEW_MAX_H))
                                        .overflow_y_scroll()
                                        .track_scroll(&self.preview_scroll)
                                        .px(px(space::S3))
                                        .py(px(space::S2))
                                        .child(body),
                                )
                                .child(crate::design::scroll::bar(
                                    "ai-preview-scroll",
                                    &self.preview_scroll,
                                    g.field_r,
                                )),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        let show = matches!(self.phase, RewritePhase::Streaming | RewritePhase::Ready);
        if !show {
            return None;
        }
        let streaming = self.is_streaming();
        let can_apply = !streaming && !self.proposal.is_empty();
        let recently_copied = self
            .copied_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        Some(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(space::S2))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(space::S2))
                        .child(
                            Button::primary("ai-accept")
                                .sized(ButtonSize::Sm)
                                .icon("check")
                                .disabled(!can_apply)
                                .label(loc("Accept", "替换原文"))
                                .on_click(cx.listener(|this, _, _, cx| this.accept(cx))),
                        )
                        .child(
                            Button::outline("ai-insert-below")
                                .sized(ButtonSize::Sm)
                                .icon("plus")
                                .disabled(!can_apply)
                                .label(loc("Insert Below", "插入下方"))
                                .on_click(cx.listener(|this, _, _, cx| this.insert_below(cx))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(space::S1))
                        .child(
                            Button::ghost("ai-copy")
                                .sized(ButtonSize::Sm)
                                .icon(if recently_copied { "check" } else { "copy" })
                                .disabled(self.proposal.is_empty())
                                .label(if recently_copied {
                                    loc("Copied", "已复制")
                                } else {
                                    loc("Copy", "复制")
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.copy_proposal(cx))),
                        )
                        .child(
                            Button::ghost("ai-retry")
                                .sized(ButtonSize::Sm)
                                .icon("sync-ring")
                                .disabled(streaming)
                                .label(loc("Retry", "重试"))
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .child(
                            Button::ghost("ai-discard")
                                .sized(ButtonSize::Sm)
                                .label(loc("Discard", "放弃"))
                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                        ),
                ),
        )
    }
}

impl Render for AiRewritePopover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        Popover::new("ai-rewrite-popover")
            .padded()
            .w(px(POPOVER_W))
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                let key = ev.keystroke.key.as_str();
                if key == "escape" {
                    cx.stop_propagation();
                    this.close(cx);
                } else if key == "enter"
                    && crate::shortcuts::secondary(&ev.keystroke.modifiers)
                    && this.phase == RewritePhase::Ready
                    && !this.proposal.is_empty()
                {
                    cx.stop_propagation();
                    this.accept(cx);
                }
            }))
            .child(self.render_header(cx))
            .child(self.render_presets(cx))
            .child(self.render_prompt_bar(window, cx))
            .children(self.render_preview(cx))
            .children(self.render_actions(cx))
            .into_any_element()
    }
}

pub struct AiSettingsState {
    store: AiConfigStore,
    config: AiConfig,
    name_field: Entity<TextField>,
    base_url_field: Entity<TextField>,
    model_field: Entity<TextField>,
    api_key_field: Entity<TextField>,
    _subs: Vec<Subscription>,
    show_key: bool,
    status: Option<(bool, String)>,
    testing: bool,
    test_cancel: Option<CancelToken>,
    test_task: Option<Task<()>>,
}

impl Drop for AiSettingsState {
    fn drop(&mut self) {
        self.abort_test();
    }
}

impl AiSettingsState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let store = AiConfigStore::default_store();
        let config = store.load();
        let name_field = cx.new(|cx| TextField::new("OpenAI", cx));
        let base_url_field = cx.new(|cx| TextField::new("https://api.openai.com/v1", cx));
        let model_field = cx.new(|cx| TextField::new("gpt-4o-mini", cx));
        let api_key_field = cx.new(|cx| {
            let mut f = TextField::new("sk-...", cx);
            f.masked = true;
            f
        });
        let s1 = cx.subscribe(&name_field, |this, _, ev: &TextFieldEvent, cx| {
            if *ev == TextFieldEvent::Submit {
                this.save_current(cx);
            } else {
                this.status = None;
                cx.notify();
            }
        });
        let s2 = cx.subscribe(&base_url_field, |this, _, ev: &TextFieldEvent, cx| {
            if *ev == TextFieldEvent::Submit {
                this.save_current(cx);
            } else {
                this.status = None;
                cx.notify();
            }
        });
        let s3 = cx.subscribe(&model_field, |this, _, ev: &TextFieldEvent, cx| {
            if *ev == TextFieldEvent::Submit {
                this.save_current(cx);
            } else {
                this.status = None;
                cx.notify();
            }
        });
        let s4 = cx.subscribe(&api_key_field, |this, _, ev: &TextFieldEvent, cx| {
            if *ev == TextFieldEvent::Submit {
                this.save_current(cx);
            } else {
                this.status = None;
                cx.notify();
            }
        });

        let mut me = AiSettingsState {
            store,
            config,
            name_field,
            base_url_field,
            model_field,
            api_key_field,
            _subs: vec![s1, s2, s3, s4],
            show_key: false,
            status: None,
            testing: false,
            test_cancel: None,
            test_task: None,
        };
        me.sync_fields_from_selected(cx);
        me
    }

    #[allow(dead_code)]
    pub fn config(&self) -> &AiConfig {
        &self.config
    }

    fn abort_test(&mut self) {
        if let Some(tok) = self.test_cancel.take() {
            tok.store(true, Ordering::Relaxed);
        }
        self.test_task = None;
        self.testing = false;
    }

    fn sync_fields_from_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(profile) = self.config.selected_profile().cloned() {
            self.name_field.update(cx, |f, cx| f.set_text(&profile.name, cx));
            self.base_url_field
                .update(cx, |f, cx| f.set_text(&profile.base_url, cx));
            self.model_field.update(cx, |f, cx| f.set_text(&profile.model, cx));
            self.api_key_field
                .update(cx, |f, cx| f.set_text(&profile.api_key, cx));
        } else {
            self.name_field.update(cx, |f, cx| f.set_text("", cx));
            self.base_url_field.update(cx, |f, cx| f.set_text("", cx));
            self.model_field.update(cx, |f, cx| f.set_text("", cx));
            self.api_key_field.update(cx, |f, cx| f.set_text("", cx));
        }
    }

    fn apply_fields_to_selected(&mut self, cx: &App) -> Result<(), String> {
        let name = self.name_field.read(cx).text.trim().to_string();
        let base_url = self.base_url_field.read(cx).text.trim().to_string();
        let model = self.model_field.read(cx).text.trim().to_string();
        let api_key = self.api_key_field.read(cx).text.trim().to_string();
        if !base_url.is_empty() {
            validate_endpoint_url(&base_url).map_err(|e| e.to_string())?;
        }
        if let Some(profile) = self.config.selected_profile_mut() {
            if !name.is_empty() {
                profile.name = name;
            }
            profile.base_url = base_url;
            profile.model = model;
            profile.api_key = api_key;
        }
        Ok(())
    }

    pub fn toggle_enabled(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.apply_fields_to_selected(cx) {
            self.status = Some((false, e));
            cx.notify();
            return;
        }
        self.config.enabled = !self.config.enabled;
        match self.store.save(&self.config) {
            Ok(()) => self.status = None,
            Err(e) => self.status = Some((false, e.to_string())),
        }
        cx.notify();
    }

    pub fn select_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        let _ = self.apply_fields_to_selected(cx);
        self.config.active_profile_id = Some(id.to_string());
        self.sync_fields_from_selected(cx);
        let _ = self.store.save(&self.config);
        self.status = None;
        cx.notify();
    }

    pub fn add_preset(&mut self, preset: AiProfile, cx: &mut Context<Self>) {
        let _ = self.apply_fields_to_selected(cx);
        self.config.add_profile(preset);
        self.sync_fields_from_selected(cx);
        let _ = self.store.save(&self.config);
        self.status = None;
        cx.notify();
    }

    pub fn delete_selected_profile(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.config.selected_profile().map(|p| p.id.clone()) else {
            return;
        };
        self.config.remove_profile(&id);
        self.store.delete_api_key(&id);
        self.sync_fields_from_selected(cx);
        let _ = self.store.save(&self.config);
        self.status = None;
        cx.notify();
    }

    pub fn set_protocol(&mut self, protocol: AiProtocol, cx: &mut Context<Self>) {
        let _ = self.apply_fields_to_selected(cx);
        if let Some(profile) = self.config.selected_profile_mut() {
            let old_url_default = profile.protocol.default_base_url();
            let old_model_default = profile.protocol.default_model();
            profile.protocol = protocol;
            if profile.base_url.is_empty() || profile.base_url == old_url_default {
                profile.base_url = protocol.default_base_url().into();
            }
            if profile.model.is_empty() || profile.model == old_model_default {
                profile.model = protocol.default_model().into();
            }
        }
        self.sync_fields_from_selected(cx);
        self.status = None;
        cx.notify();
    }

    pub fn toggle_show_key(&mut self, cx: &mut Context<Self>) {
        self.show_key = !self.show_key;
        let masked = !self.show_key;
        self.api_key_field.update(cx, |f, cx| {
            f.masked = masked;
            cx.notify();
        });
        cx.notify();
    }

    pub fn save_current(&mut self, cx: &mut Context<Self>) {
        if let Err(err) = self.apply_fields_to_selected(cx) {
            self.status = Some((false, err));
            cx.notify();
            return;
        }
        if let Some(profile) = self.config.selected_profile()
            && let Err(err) = validate_endpoint_url(&profile.base_url)
        {
            self.status = Some((false, err.to_string()));
            cx.notify();
            return;
        }
        match self.store.save(&self.config) {
            Ok(()) => {
                self.status = Some((
                    true,
                    loc("AI configuration saved.", "AI 配置已保存。").to_string(),
                ));
            }
            Err(e) => {
                self.status = Some((false, e.to_string()));
            }
        }
        cx.notify();
    }

    pub fn test_connection(&mut self, cx: &mut Context<Self>) {
        self.abort_test();
        if let Err(err) = self.apply_fields_to_selected(cx) {
            self.status = Some((false, err));
            cx.notify();
            return;
        }
        let Some(profile) = self.config.selected_profile().cloned() else {
            self.status = Some((
                false,
                loc("Add a provider profile first.", "请先添加一个服务商配置。").to_string(),
            ));
            cx.notify();
            return;
        };
        if let Err(err) = profile.validate() {
            self.status = Some((false, err.to_string()));
            cx.notify();
            return;
        }
        let mut test_cfg = self.config.clone();
        test_cfg.enabled = true;
        test_cfg.active_profile_id = Some(profile.id.clone());
        test_cfg.max_tokens = Some(32);
        let req = RewriteRequest::new("hello", RewriteAction::Custom("Reply with OK.".into()));
        let (rx, token) = spawn_rewrite(test_cfg, req);
        self.testing = true;
        self.test_cancel = Some(token);
        self.status = None;
        self.test_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let mut result = None;
                loop {
                    match rx.try_recv() {
                        Ok(StreamEvent::Delta(_)) => {}
                        Ok(StreamEvent::Done { .. }) => {
                            result = Some(Ok(()));
                            break;
                        }
                        Ok(StreamEvent::Cancelled) => {
                            result = Some(Err(loc("Test cancelled.", "已取消测试。").to_string()));
                            break;
                        }
                        Ok(StreamEvent::Error(e)) => {
                            result = Some(Err(e.to_string()));
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            result = Some(Err(loc("Connection closed.", "连接意外关闭。").to_string()));
                            break;
                        }
                    }
                }
                if let Some(res) = result {
                    let _ = this.update(cx, |me, cx| {
                        me.testing = false;
                        me.test_cancel = None;
                        me.test_task = None;
                        me.status = Some(match res {
                            Ok(()) => (true, loc("Connection succeeded.", "连接测试成功。").to_string()),
                            Err(msg) => (false, msg),
                        });
                        cx.notify();
                    });
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(25)).await;
            }
        }));
        cx.notify();
    }

    pub fn render_settings_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let g = geo();
        let url_text = self.base_url_field.read(cx).text.clone();
        let url_invalid = !url_text.trim().is_empty() && validate_endpoint_url(&url_text).is_err();
        let selected = self.config.selected_profile().cloned();
        let enabled = self.config.enabled;

        let enable_row = Item::new(loc("In-App AI Inline Rewrite", "应用内 AI 原地改写"))
            .description(Some(loc(
                "Opt-in and disabled by default. No note text ever leaves your device unless you explicitly trigger AI rewrite on a selection.",
                "默认关闭且严格按需触发。除非你在选区上主动调用 AI 改写，否则任何笔记内容都不会发出网络请求。",
            )))
            .child(
                div()
                    .id("ai-enable-switch")
                    .cursor_control()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_enabled(cx)))
                    .child(Switch::new(enabled).keyed("ai-enable-switch")),
            );

        let quick_add = div()
            .w_full()
            .px(px(g.item_px))
            .py(px(g.item_py))
            .flex()
            .flex_col()
            .gap(px(space::S2))
            .child(
                div()
                    .text_size(px(g.text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color::muted_foreground())
                    .child(loc("Provider Profiles", "服务商配置")),
            )
            .child({
                let mut pills = div().w_full().flex().flex_wrap().gap(px(6.));
                for (i, prof) in self.config.profiles.iter().enumerate() {
                    let is_sel = selected.as_ref().is_some_and(|s| s.id == prof.id);
                    let id = prof.id.clone();
                    pills = pills.child(
                        Button::outline(("ai-prof", i))
                            .sized(ButtonSize::Xs)
                            .selected(is_sel)
                            .label(prof.name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| this.select_profile(&id, cx))),
                    );
                }
                pills
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        Button::secondary("ai-add-openai")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("OpenAI")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_openai(), cx);
                            })),
                    )
                    .child(
                        Button::secondary("ai-add-anthropic")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("Anthropic")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_anthropic(), cx);
                            })),
                    )
                    .child(
                        Button::secondary("ai-add-gemini")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("Gemini")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_gemini(), cx);
                            })),
                    )
                    .child(
                        Button::secondary("ai-add-deepseek")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("DeepSeek")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_deepseek(), cx);
                            })),
                    )
                    .child(
                        Button::secondary("ai-add-ollama")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("Ollama")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_ollama(), cx);
                            })),
                    )
                    .child(
                        Button::secondary("ai-add-lmstudio")
                            .sized(ButtonSize::Xs)
                            .icon("plus")
                            .label("LM Studio")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.add_preset(AiProfile::preset_lm_studio(), cx);
                            })),
                    ),
            );

        let editor_form = selected.map(|prof| {
            let name_focused = self.name_field.read(cx).is_focused(window);
            let url_focused = self.base_url_field.read(cx).is_focused(window);
            let model_focused = self.model_field.read(cx).is_focused(window);
            let key_focused = self.api_key_field.read(cx).is_focused(window);
            let key_optional = !prof.requires_api_key();

            div()
                .w_full()
                .px(px(g.item_px))
                .py(px(g.item_py))
                .flex()
                .flex_col()
                .gap(px(space::S3))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(space::S3))
                        .child(
                            div()
                                .text_size(px(g.text))
                                .text_color(color::foreground())
                                .child(loc("Protocol", "协议类型")),
                        )
                        .child(
                            Segmented::new()
                                .named("ai-protocol-seg")
                                .children(AiProtocol::ALL.into_iter().enumerate().map(|(idx, proto)| {
                                    Segment::new(("ai-proto", idx), proto.label())
                                        .selected(prof.protocol == proto)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_protocol(proto, cx);
                                        }))
                                })),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(space::S1))
                        .child(
                            div()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .child(loc("Profile Name", "配置名称")),
                        )
                        .child(
                            Field::new("ai-field-name")
                                .sized(FieldSize::Sm)
                                .focused(name_focused)
                                .w_full()
                                .child(self.name_field.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(space::S1))
                        .child(
                            div()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .child(loc(
                                    "Base URL (HTTPS required; http:// allowed only for localhost / 127.0.0.1)",
                                    "接口地址（强制 HTTPS；仅本地 localhost / 127.0.0.1 允许 HTTP）",
                                )),
                        )
                        .child(
                            Field::new("ai-field-url")
                                .sized(FieldSize::Sm)
                                .focused(url_focused)
                                .invalid(url_invalid)
                                .w_full()
                                .child(self.base_url_field.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(space::S1))
                        .child(
                            div()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .child(loc("Model", "模型名称")),
                        )
                        .child(
                            Field::new("ai-field-model")
                                .sized(FieldSize::Sm)
                                .focused(model_focused)
                                .w_full()
                                .child(self.model_field.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(space::S1))
                        .child(
                            div()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .child(if key_optional {
                                    loc("API Key (optional for local server)", "API 密钥（本地服务可留空）")
                                } else {
                                    loc("API Key (stored securely in keychain)", "API 密钥（安全存储于系统钥匙串）")
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(space::S2))
                                .child(
                                    Field::new("ai-field-key")
                                        .sized(FieldSize::Sm)
                                        .focused(key_focused)
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.api_key_field.clone()),
                                )
                                .child(
                                    Button::ghost("ai-toggle-key")
                                        .sized(ButtonSize::Sm)
                                        .icon(if self.show_key { "eye-open" } else { "eye" })
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_show_key(cx))),
                                ),
                        ),
                )
                .when_some(self.status.clone(), |d, (ok, msg)| {
                    d.child(
                        div()
                            .text_size(px(g.text_xs))
                            .text_color(if ok { color::success() } else { color::destructive() })
                            .child(msg),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(space::S2))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(space::S2))
                                .child(
                                    Button::primary("ai-save-profile")
                                        .sized(ButtonSize::Sm)
                                        .icon("check")
                                        .label(loc("Save", "保存配置"))
                                        .on_click(cx.listener(|this, _, _, cx| this.save_current(cx))),
                                )
                                .child(
                                    Button::outline("ai-test-profile")
                                        .sized(ButtonSize::Sm)
                                        .disabled(self.testing)
                                        .label(if self.testing {
                                            loc("Testing...", "测试中…")
                                        } else {
                                            loc("Test Connection", "测试连接")
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))),
                                ),
                        )
                        .child(
                            Button::destructive("ai-delete-profile")
                                .sized(ButtonSize::Sm)
                                .icon("bin")
                                .label(loc("Delete", "删除"))
                                .on_click(cx.listener(|this, _, _, cx| this.delete_selected_profile(cx))),
                        ),
                )
        });

        Card::new("settings-ai-rewrite")
            .w_full()
            .overflow_hidden()
            .child(enable_row)
            .child(Separator::new())
            .child(quick_add)
            .when_some(editor_form, |card, form| card.child(Separator::new()).child(form))
            .into_any_element()
    }
}

impl Render for AiSettingsState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_settings_card(window, cx)
    }
}

pub fn render_ai_settings(state: &Entity<AiSettingsState>) -> AnyElement {
    state.clone().into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{AiRewriteEvent, DiffRunKind, apply_event_to_core, build_diff_runs};
    use fdl_core::ai_rewrite::{capture_target, inline_diff};
    use fdl_core::editor::core::{Core, Pos, Selection};
    use fdl_core::model::{Block, Document};

    #[test]
    fn diff_runs_map_deletions_and_insertions_to_exact_byte_ranges() {
        let segs = inline_diff("hello old world", "hello new world");
        let (text, runs) = build_diff_runs(&segs);
        assert_eq!(text, "hello oldnew world");
        assert_eq!(runs.len(), 2);
        assert_eq!((&text[runs[0].0.clone()], runs[0].1), ("old", DiffRunKind::Delete));
        assert_eq!((&text[runs[1].0.clone()], runs[1].1), ("new", DiffRunKind::Insert));
    }

    #[test]
    fn apply_event_to_core_executes_replace_and_insert_in_single_undo_step() {
        let mut doc = Document::default();
        doc.blocks = vec![Block::text("Draft line")];
        let b0 = doc.blocks[0].id;
        let mut core = Core::new(doc);
        core.sel = Selection {
            anchor: Pos::new(b0, 0),
            head: Pos::new(b0, "Draft line".len()),
        };
        let target = capture_target(&core).unwrap();
        let ev = AiRewriteEvent::Accept {
            target: target.clone(),
            text: "Polished line".into(),
        };
        assert!(apply_event_to_core(&mut core, &ev));
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Polished line");
        assert!(core.undo());
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Draft line");
        assert!(!core.undo());

        let ev_below = AiRewriteEvent::InsertBelow {
            target,
            text: "Follow-up line".into(),
        };
        assert!(apply_event_to_core(&mut core, &ev_below));
        assert_eq!(core.doc.blocks.len(), 2);
        assert_eq!(core.doc.blocks[1].text.plain_text(), "Follow-up line");
        assert!(core.undo());
        assert_eq!(core.doc.blocks.len(), 1);
        assert!(!core.undo());
    }
}
