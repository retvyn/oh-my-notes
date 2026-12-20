use crate::theme::{self, Theme, craft};
use crate::time::civil;
use gpui::*;
use std::cell::RefCell;
use std::rc::Rc;

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).flex_none().text_color(color)
}

pub use crate::design::ToastTone as ToastKind;

pub fn list_header_text() -> Hsla {
    theme::c(0x88898b)
}

pub fn list_line() -> Hsla {
    theme::ca(craft::N1000, 0.045)
}

pub fn row_hover(s: StyleRefinement) -> StyleRefinement {
    s.bg(Theme::fill_hover()).border_color(transparent_black()).rounded(px(ROW_RADIUS))
}

pub fn row_line(touches_lit: bool) -> Hsla {
    if touches_lit { transparent_black() } else { list_line() }
}

pub fn spinner(t: f32, color: Hsla) -> Div {
    let mut bars = div().h(px(14.)).flex().items_center().gap(px(3.));
    for i in 0..3 {
        let w = 0.5 + 0.5 * (std::f32::consts::TAU * (t * 1.25 - i as f32 * 0.18)).sin();
        bars = bars.child(div().w(px(3.)).h(px(5. + 9. * w)).rounded(px(1.5)).bg(color.opacity(0.55 + 0.45 * w)));
    }
    bars
}

pub const ROW_RADIUS: f32 = 6.;

const TIP_FIRST_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
const TIP_WARM_WINDOW: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Default)]
struct TooltipWarmup {
    active: usize,
    warm_until: Option<web_time::Instant>,
    touch_suppressed: bool,
    reset_gen: u64,
    hooked: bool,
}

impl TooltipWarmup {
    fn is_warm(&self, now: web_time::Instant) -> bool {
        !self.touch_suppressed && (self.active > 0 || self.warm_until.is_some_and(|until| now < until))
    }
    fn reveal(&mut self) {
        self.active += 1;
        self.warm_until = None;
    }
    fn hide(&mut self, now: web_time::Instant, was_revealed: bool, reset: bool) {
        if !was_revealed { return; }
        self.active = self.active.saturating_sub(1);
        if reset {
            self.warm_until = None;
        } else if self.active == 0 {
            self.warm_until = Some(now + TIP_WARM_WINDOW);
        }
    }
    fn reset(&mut self) {
        self.warm_until = None;
        self.reset_gen = self.reset_gen.wrapping_add(1);
    }
    fn clear_hook(&mut self) { self.hooked = false; }
    fn claim_hook(&mut self) -> bool {
        if self.hooked { return false; }
        self.hooked = true;
        true
    }
}

pub struct Tooltip {
    label: SharedString,
    anchor: Option<Bounds<Pixels>>,
    origin: Point<Pixels>,
    side: TipSide,
    window_id: WindowId,
    revealed: bool,
    instant: bool,
    suppressed: bool,
    revealed_at: Option<web_time::Instant>,
    reset_gen: u64,
    _delay_task: Option<Task<()>>,
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        if !self.revealed { return; }
        let now = web_time::Instant::now();
        let pressed = self.anchor.is_some() && TIP_PRESSED.get() == self.anchor;
        TIP_WARMUP.with(|m| {
            if let Some(w) = m.borrow_mut().get_mut(&self.window_id) {
                let reset = pressed || w.reset_gen != self.reset_gen;
                w.hide(now, true, reset);
            }
        });
    }
}

thread_local! {
    static TIP_PRESSED: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
    static TIP_WARMUP: RefCell<std::collections::HashMap<WindowId, TooltipWarmup>> = RefCell::new(std::collections::HashMap::new());
}

fn tip_reset(window_id: WindowId) {
    TIP_WARMUP.with(|m| { m.borrow_mut().entry(window_id).or_default().reset(); });
}

#[derive(Clone, Copy, PartialEq)]
pub enum TipSide {
    Below,
    Above,
    Right,
}

const TIP_GAP: f32 = 10.;
const TIP_ARROW: f32 = 5.;
const TIP_PAD: f32 = 2. * crate::design::G.tip_py;
fn tip_bg() -> Hsla { crate::design::color::foreground() }

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.suppressed || !self.revealed || self.label.is_empty() || self.anchor.is_some() && TIP_PRESSED.get() == self.anchor {
            return div().into_any_element();
        }
        let opacity = if self.instant || crate::design::motion::reduced(cx) {
            1.
        } else {
            let raw = self.revealed_at.map_or(1., |t| (t.elapsed().as_secs_f32() / crate::design::motion::FAST.as_secs_f32()).clamp(0., 1.));
            if raw < 1. { window.request_animation_frame(); }
            crate::design::motion::fast_out(raw)
        };
        let lines: Vec<SharedString> = self.label.split('\n').map(|l| SharedString::from(l.to_string())).collect();
        let single_line = lines.len() == 1;
        let g = crate::design::geo();
        let tip_line = crate::design::text::xs_line();
        let bubble = div()
            .px(px(g.tip_px))
            .py(px(g.tip_py))
            .rounded(px(g.tip_r))
            .bg(tip_bg())
            .text_color(crate::design::color::background())
            .text_size(px(g.text_xs))
            .line_height(px(tip_line))
            .font_family(theme::ui_family())
            .whitespace_nowrap()
            .flex()
            .flex_col()
            .children(lines.iter().map(|l| {
                let t = ui_text(l.clone());
                if single_line { t.optical() } else { t }
            }));
        let Some(anchor) = self.anchor else {
            return div().pl(px(8.)).pt(px(10.)).opacity(opacity).child(bubble).into_any_element();
        };
        let mut style = window.text_style();
        style.font_family = theme::ui_family().into();
        let text_w = lines
            .iter()
            .map(|l| {
                let runs = ui_text(l.clone()).runs(&style);
                window.text_system().shape_line(l.clone(), px(g.text_xs), &runs, None).width
            })
            .fold(px(0.), |a, b| a.max(b));
        let w = text_w + px(2. * g.tip_px);
        let h = px(TIP_PAD + tip_line * lines.len() as f32);
        let vp = window.viewport_size();
        let gap = px(TIP_GAP);
        let s = px(TIP_ARROW);
        let (x, y, arrow): (Pixels, Pixels, Box<dyn Fn(&mut PathBuilder)>) = if self.side == TipSide::Right
            && (anchor.right() + gap + w <= vp.width || anchor.left() - gap - w < px(0.))
        {
            let x = anchor.right() + gap;
            let cy = anchor.center().y;
            let y = (cy - h / 2.).min(vp.height - h).max(px(0.));
            let tip_y = cy.max(y + px(10.)).min(y + h - px(10.));
            (x, y, Box::new(move |p: &mut PathBuilder| {
                p.move_to(point(x, tip_y - s));
                p.line_to(point(x - s * 0.88, tip_y - px(0.8)));
                p.line_to(point(x - s * 0.88, tip_y + px(0.8)));
                p.line_to(point(x, tip_y + s));
            }))
        } else if self.side == TipSide::Right {
            let x = anchor.left() - gap - w;
            let cy = anchor.center().y;
            let y = (cy - h / 2.).min(vp.height - h).max(px(0.));
            let tip_y = cy.max(y + px(10.)).min(y + h - px(10.));
            let bx = x + w;
            (x, y, Box::new(move |p: &mut PathBuilder| {
                p.move_to(point(bx, tip_y - s));
                p.line_to(point(bx + s * 0.88, tip_y - px(0.8)));
                p.line_to(point(bx + s * 0.88, tip_y + px(0.8)));
                p.line_to(point(bx, tip_y + s));
            }))
        } else {
            let cx = anchor.center().x;
            let x = (cx - w / 2.).min(vp.width - w).max(px(0.));
            let fits_below = anchor.bottom() + gap + h <= vp.height;
            let fits_above = anchor.top() - gap - h >= px(0.);
            let below = if self.side == TipSide::Above { !fits_above } else { fits_below };
            let y = if below { anchor.bottom() + gap } else { anchor.top() - gap - h };
            let tip_x = cx.max(x + px(10.)).min(x + w - px(10.));
            let (base, apex) = if below { (y, y - s) } else { (y + h, y + h + s) };
            (x, y, Box::new(move |p: &mut PathBuilder| {
                p.move_to(point(tip_x - s, base));
                p.line_to(point(tip_x - px(0.8), apex + (base - apex) * 0.12));
                p.line_to(point(tip_x + px(0.8), apex + (base - apex) * 0.12));
                p.line_to(point(tip_x + s, base));
            }))
        };
        let o = self.origin;
        let arrow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let mut p = PathBuilder::fill();
                arrow(&mut p);
                p.close();
                if let Ok(path) = p.build() {
                    window.paint_path(path, tip_bg());
                }
            },
        )
        .absolute()
        .size(px(1.));
        div()
            .size(px(1.))
            .opacity(opacity)
            .child(div().absolute().left(x - o.x).top(y - o.y).child(bubble))
            .child(arrow)
            .into_any_element()
    }
}

pub trait TipExt: Sized {
    fn tip(self, text: &str, keys: Option<&str>) -> Self {
        let text = crate::settings::label(text);
        let label = match keys {
            Some(k) => match crate::settings::lang() {
                crate::settings::Lang::Zh | crate::settings::Lang::ZhTw | crate::settings::Lang::Ja => format!("{text}（{k}）"),
                crate::settings::Lang::Ko => format!("{text}({k})"),
                _ => format!("{text} ({k})"),
            },
            None => text.to_string(),
        };
        self.tip_label(label, TipSide::Below)
    }
    fn tip_above(self, text: &str, keys: Option<&str>) -> Self {
        self.tip_label(doc_tip(text, keys, None), TipSide::Above)
    }
    fn tip_md(self, text: &str, keys: Option<&str>, md: Option<&str>) -> Self {
        self.tip_label(doc_tip(text, keys, md), TipSide::Above)
    }
    fn tip_label(self, label: String, side: TipSide) -> Self;
}

pub trait TitleBarExt: InteractiveElement + Sized {
    fn title_bar(self) -> Self {
        if cfg!(target_os = "windows") { return self.occlude().window_control_area(WindowControlArea::Drag); }
        self.on_mouse_down(MouseButton::Left, |ev, window, _| match ev.click_count {
            1 => window.start_window_move(),
            2 => window.titlebar_double_click(),
            _ => {}
        })
    }
    fn no_drag(self) -> Self {
        let element = if cfg!(target_os = "windows") { self.occlude() } else { self };
        element.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> TitleBarExt for E {}

pub(crate) const WINDOW_CONTROLS_W: f32 = if cfg!(target_os = "windows") { 163. } else { 0. };
pub(crate) fn header_right_inset() -> f32 {
    if cfg!(target_os = "windows") { WINDOW_CONTROLS_W } else { (crate::app::HEADER_H - crate::app::HEADER_ACTIONS_H) / 2. }
}

pub(crate) fn window_controls(window: &Window) -> Option<Div> {
    if !cfg!(target_os = "windows") { return None; }
    let (hover, pressed) = crate::design::toolbar::ghost_fills(false);
    let ink = crate::design::color::foreground();
    let button = |id: &'static str, area: WindowControlArea, label: &'static str| {
        div().id(id).size(px(crate::app::HEADER_ACTIONS_H)).mx(px(7.)).rounded(px(8.)).flex_none().flex().items_center().justify_center().cursor_default()
            .occlude()
            .window_control_area(area)
            .hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed)).tip(label, None)
    };
    let maximized = window.is_maximized();
    Some(div().absolute().top_0().right_0().h(px(crate::app::HEADER_H)).flex().items_center().title_bar()
        .child(div().mx(px(12.)).w(px(1.)).h(px(18.)).bg(Theme::line_divider()))
        .child(button("window-minimize", WindowControlArea::Min, crate::settings::tr("最小化", "Minimize"))
            .child(icon("minus", 18., ink)))
        .child(button("window-maximize", WindowControlArea::Max, if maximized { crate::settings::tr("还原", "Restore") } else { crate::settings::tr("最大化", "Maximize") }).child(icon(if maximized { "copy" } else { "expand" }, 18., ink)))
        .child(button("window-close", WindowControlArea::Close, crate::settings::tr("关闭", "Close"))
            .child(icon("x", 18., ink))))
}

pub fn doc_tip(text: &str, keys: Option<&str>, md: Option<&str>) -> String {
    let text = crate::settings::text(text);
    let mut s = match keys {
        Some(k) => format!("{text} ({k})"),
        None => text.to_string(),
    };
    if let Some(m) = md {
        s.push_str("\nMarkdown: ");
        s.push_str(crate::settings::text(m));
    }
    s
}

impl TipExt for Stateful<Div> {
    fn tip_label(self, label: String, side: TipSide) -> Self {
        let label = SharedString::from(label);
        tip_with(self, side, move |_| Some(label.clone()))
    }
}

pub fn tip_cut_text(el: Stateful<Div>, text: SharedString, cut: impl Fn() -> bool + 'static) -> Stateful<Div> {
    tip_with(el, TipSide::Below, move |window| {
        if !cut() { return None; }
        let mut wrap = window.text_system().line_wrapper(font(theme::ui_family()), px(crate::design::geo().text_xs));
        let mut lines = vec![];
        for para in text.split('\n') {
            let mut at = 0;
            for b in wrap.wrap_line(&[LineFragment::text(para)], px(CUT_TIP_W), IndentAdjustment::NoIndent) {
                lines.push(para[at..b.ix].trim_end().to_string());
                at = b.ix;
            }
            lines.push(para[at..].to_string());
        }
        if lines.len() > CUT_TIP_LINES { lines.truncate(CUT_TIP_LINES); lines.last_mut().unwrap().push('…'); }
        Some(lines.join("\n").into())
    })
}
const CUT_TIP_W: f32 = 320.;
const CUT_TIP_LINES: usize = 12;

fn tip_with(el: Stateful<Div>, side: TipSide, label: impl Fn(&mut Window) -> Option<SharedString> + 'static) -> Stateful<Div> {
    {
        let bounds = Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
        let record = bounds.clone();
        let press = bounds.clone();
        el.child(canvas(move |b, window, _| {
            record.set(Some(b));
            if TIP_PRESSED.get() == Some(b) && !b.contains(&window.mouse_position()) { TIP_PRESSED.set(None); }
            let wid = window.window_handle().window_id();
            TIP_WARMUP.with(|m| { if let Some(w) = m.borrow_mut().get_mut(&wid) { w.clear_hook(); } });
            wid
        }, move |_, wid, window, _| {
            let install = TIP_WARMUP.with(|m| m.borrow_mut().entry(wid).or_default().claim_hook());
            if !install { return; }
            window.on_mouse_event(move |_: &LongPressEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    TIP_WARMUP.with(|m| { m.borrow_mut().entry(wid).or_default().touch_suppressed = true; });
                }
            });
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    TIP_WARMUP.with(|m| {
                        if let Some(w) = m.borrow_mut().get_mut(&wid) && w.touch_suppressed { w.touch_suppressed = false; }
                    });
                }
            });
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                if phase == DispatchPhase::Capture { tip_reset(wid); }
            });
        }).absolute().inset_0())
            .capture_any_mouse_down(move |_, window, _| {
                TIP_PRESSED.set(press.get());
                tip_reset(window.window_handle().window_id());
            })
            .tooltip_show_delay(std::time::Duration::ZERO).tooltip(move |window, cx| {
            let origin = window.mouse_position() + point(px(1.), px(1.));
            let anchor = bounds.get();
            let label = label(window).unwrap_or_default();
            let window_id = window.window_handle().window_id();
            let now = web_time::Instant::now();
            let (suppressed, warm, reset_gen) = TIP_WARMUP.with(|m| {
                let mut map = m.borrow_mut();
                let w = map.entry(window_id).or_default();
                let warm = w.is_warm(now);
                if warm { w.reveal(); }
                (w.touch_suppressed, warm, w.reset_gen)
            });
            cx.new(|cx| {
                let delay_task = (!suppressed && !warm && !label.is_empty()).then(|| {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(TIP_FIRST_DELAY).await;
                        let _ = this.update(cx, |tip: &mut Tooltip, cx| {
                            if tip.suppressed || tip.revealed { return; }
                            let ok = TIP_WARMUP.with(|m| {
                                let mut map = m.borrow_mut();
                                let w = map.entry(tip.window_id).or_default();
                                if w.touch_suppressed || w.reset_gen != tip.reset_gen { return false; }
                                w.reveal();
                                true
                            });
                            if ok {
                                tip.revealed = true;
                                tip.revealed_at = Some(web_time::Instant::now());
                                cx.notify();
                            }
                        });
                    })
                });
                Tooltip {
                    label,
                    anchor,
                    origin,
                    side,
                    window_id,
                    revealed: warm,
                    instant: warm,
                    suppressed,
                    revealed_at: warm.then_some(now),
                    reset_gen,
                    _delay_task: delay_task,
                }
            }).into()
        })
    }
}

pub fn format_time(secs: u64) -> String {
    let now = crate::time::now();
    let (y, mo, d, h, mi) = civil(secs);
    let (ny, nmo, nd, _, _) = civil(now);
    let (yy, ymo, yd, _, _) = civil(now.saturating_sub(86_400));
    if (y, mo, d) == (ny, nmo, nd) {
        crate::localized_format!("今天 {h:02}:{mi:02}", "Today {h:02}:{mi:02}")
    } else if (y, mo, d) == (yy, ymo, yd) {
        crate::localized_format!("昨天 {h:02}:{mi:02}", "Yesterday {h:02}:{mi:02}")
    } else if y == ny {
        crate::localized_format!("{mo}月{d}日", "{mo:02}-{d:02}")
    } else {
        crate::localized_format!("{y}年{mo}月{d}日", "{y}-{mo:02}-{d:02}")
    }
}

pub fn format_date(secs: u64) -> String {
    let (y, mo, d, _, _) = civil(secs);
    crate::localized_format!("{y}年{mo}月{d}日", "{y}-{mo:02}-{d:02}")
}

pub fn format_relative(secs: u64) -> String {
    let ago = crate::time::now().saturating_sub(secs);
    match ago {
        0..60 => crate::settings::text("几秒前").into(),
        60..3600 => crate::localized_format!("{} 分钟前", "{} min ago", ago / 60),
        3600..86_400 => crate::localized_count!(ago / 3600, "{} 小时前", "{} hour ago", "{} hours ago", ago / 3600),
        _ => format_date(secs),
    }
}

pub fn format_visit(secs: u64) -> String {
    let now = crate::time::now();
    let ago = now.saturating_sub(secs);
    if ago < 60 {
        return crate::settings::tr("刚刚", "just now").into();
    }
    if ago < 3600 {
        return crate::localized_format!("{} 分钟前", "{} min ago", ago / 60);
    }
    let (y, mo, d, h, mi) = civil(secs);
    let day = |back: u64| {
        let (y, mo, d, _, _) = civil(now.saturating_sub(back * 86_400));
        (y, mo, d)
    };
    let names = [crate::settings::tr("今天", "Today"), crate::settings::tr("昨天", "Yesterday"), crate::settings::tr("前天", "Two days ago")];
    if let Some(name) = (0..3).find(|&b| day(b) == (y, mo, d)).map(|b| names[b as usize]) {
        format!("{name} {h:02}:{mi:02}")
    } else if y == civil(now).0 {
        crate::localized_format!("{mo}月{d}日 {h:02}:{mi:02}", "{mo:02}-{d:02} {h:02}:{mi:02}")
    } else {
        crate::localized_format!("{y}年{mo}月{d}日", "{y}-{mo:02}-{d:02}")
    }
}

pub fn is_cjk_punct(ch: char) -> bool {
    matches!(ch, '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301B}'
        | '\u{FF01}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}' | '\u{FF5B}'..='\u{FF65}')
}

#[cfg(target_os = "macos")]
pub const CJK_PUNCT_FONT: &str = "PingFang SC";
#[cfg(not(target_os = "macos"))]
pub const CJK_PUNCT_FONT: &str = "Microsoft YaHei";

pub fn cjk_punct_font() -> Option<&'static str> { crate::fonts::cjk_punct_installed().then_some(CJK_PUNCT_FONT) }

pub struct UiText {
    text: SharedString,
    hit: Option<(Vec<std::ops::Range<usize>>, Hsla)>,
    optical: bool,
    strut: bool,
    end: bool,
    cut: Option<Rc<std::cell::Cell<bool>>>,
}

pub fn ui_text(text: impl Into<SharedString>) -> UiText {
    UiText { text: text.into(), hit: None, optical: false, strut: false, end: false, cut: None }
}

pub struct UiTextLayout {
    runs: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    ellipsis: Option<SharedString>,
    full: Rc<RefCell<Option<ShapedLine>>>,
    font: Font,
}

impl UiText {
    pub fn optical(mut self) -> Self { self.optical = true; self }

    pub fn end(mut self) -> Self { self.end = true; self }

    pub fn cut(mut self, cut: Rc<std::cell::Cell<bool>>) -> Self { self.cut = Some(cut); self }

    pub fn strut(mut self) -> Self { self.strut = true; self }

    pub fn hits(mut self, ranges: Vec<std::ops::Range<usize>>, color: Hsla) -> Self {
        self.hit = (!ranges.is_empty()).then_some((ranges, color));
        self
    }

    fn runs(&self, style: &TextStyle) -> Vec<TextRun> {
        match &self.hit {
            Some((r, c)) => ui_runs(&self.text, style, r, *c),
            None => ui_runs(&self.text, style, &[], style.color),
        }
    }
}

pub fn ui_runs(text: &str, style: &TextStyle, hits: &[std::ops::Range<usize>], hit_color: Hsla) -> Vec<TextRun> {
    let mut cuts = vec![0, text.len()];
    for (i, ch) in text.char_indices() {
        if is_cjk_punct(ch) {
            cuts.extend([i, i + ch.len_utf8()]);
        }
    }
    for r in hits {
        cuts.extend([r.start.min(text.len()), r.end.min(text.len())]);
    }
    cuts.sort();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let mut run = style.to_run(w[1] - w[0]);
            if text[w[0]..w[1]].chars().all(is_cjk_punct) && !crate::fonts::own_glyphs(&run.font.family).cjk_punct && let Some(f) = cjk_punct_font() {
                run.font.family = f.into();
            }
            if hits.iter().any(|r| r.start <= w[0] && w[1] <= r.end) {
                run.color = hit_color;
            }
            run
        })
        .collect()
}

fn truncate_prefix_len(text: &str, mut fits: impl FnMut(usize) -> bool) -> usize {
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let (mut lo, mut hi) = (0usize, bounds.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(bounds[mid]) { lo = mid } else { hi = mid - 1 }
    }
    bounds[lo]
}

fn slice_runs(runs: &[TextRun], cut: usize, suffix_runs: &[TextRun]) -> Vec<TextRun> {
    let mut out = vec![];
    let mut at = 0;
    for r in runs {
        if at >= cut { break }
        let mut r = r.clone();
        r.len = r.len.min(cut - at);
        at += r.len;
        out.push(r);
    }
    out.extend_from_slice(suffix_runs);
    out
}

fn truncated(line: &ShapedLine, runs: &[TextRun], suffix: &str, font_size: Pixels, width: Pixels, window: &mut Window) -> ShapedLine {
    let text = line.text.clone();
    let mut suffix_runs: Vec<TextRun> = runs.last().cloned().into_iter().collect();
    if let Some(r) = suffix_runs.first_mut() {
        r.len = suffix.len();
        r.font.family = theme::ui_family().into();
    }
    if crate::editor::bidi::has_rtl(&text) {
        let mut best: Option<ShapedLine> = None;
        let cut = truncate_prefix_len(&text, |end| {
            let out = slice_runs(runs, end, &suffix_runs);
            let s: SharedString = format!("{}{}", &text[..end], suffix).into();
            let shaped = window.text_system().shape_line(s, font_size, &out, None);
            if shaped.width <= width {
                best = Some(shaped);
                true
            } else {
                false
            }
        });
        if let Some(shaped) = best.filter(|s| s.text.len() == cut + suffix.len()) { return shaped }
        let out = slice_runs(runs, cut, &suffix_runs);
        let s: SharedString = format!("{}{}", &text[..cut], suffix).into();
        return window.text_system().shape_line(s, font_size, &out, None);
    }
    let suffix_w = window.text_system().shape_line(suffix.to_string().into(), font_size, &suffix_runs, None).width;
    let mut cut = 0;
    for (i, ch) in text.char_indices() {
        let end = i + ch.len_utf8();
        if line.x_for_index(end) + suffix_w > width {
            break;
        }
        cut = end;
    }
    let out = slice_runs(runs, cut, &suffix_runs);
    let s: SharedString = format!("{}{}", &text[..cut], suffix).into();
    window.text_system().shape_line(s, font_size, &out, None)
}

thread_local! {
    static CAPS: RefCell<std::collections::HashMap<(FontId, u32), Option<Pixels>>> = RefCell::new(std::collections::HashMap::new());
}

fn cap_height(ts: &WindowTextSystem, id: FontId, size: Pixels) -> Option<Pixels> {
    let key = (id, f32::from(size).to_bits());
    if let Some(c) = CAPS.with(|m| m.borrow().get(&key).copied()) { return c }
    let advance = ts.advance(id, size, 'H').map(|a| a.width).unwrap_or_default();
    let h = ts.typographic_bounds(id, size, 'H').ok().map(|b| b.size.map(|v| v.abs()));
    let c = pick_cap(h, advance, ts.cap_height(id, size), ts.ascent(id, size));
    CAPS.with(|m| m.borrow_mut().insert(key, c));
    c
}

fn pick_cap(h: Option<Size<Pixels>>, advance: Pixels, font_cap: Pixels, ascent: Pixels) -> Option<Pixels> {
    let fits = |c: &Pixels| *c > px(0.) && *c < ascent;
    h.filter(|b| b.width < advance - px(0.01)).map(|b| b.height).filter(fits).or_else(|| Some(font_cap).filter(fits))
}

impl Element for UiText {
    type RequestLayoutState = UiTextLayout;
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, UiTextLayout) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height.to_pixels(font_size.into(), window.rem_size());
        let runs = if self.text.is_empty() { vec![] } else { self.runs(&style) };
        let ellipsis = style.text_overflow.as_ref().map(|(TextOverflow::Truncate(s) | TextOverflow::TruncateStart(s) | TextOverflow::TruncateMiddle(s))| s.clone());
        let full = Rc::new(RefCell::new(None));
        let (text, r, f, clip) = (self.text.clone(), runs.clone(), full.clone(), ellipsis.is_some());
        let id = window.request_measured_layout(Style::default(), move |known, avail, window, _| {
            let mut slot = f.borrow_mut();
            let line = slot.get_or_insert_with(|| window.text_system().shape_line(text.clone(), font_size, &r, None));
            let mut w = line.width.ceil();
            if clip {
                let limit = known.width.or(match avail.width {
                    AvailableSpace::Definite(x) => Some(x),
                    _ => None,
                });
                if let Some(l) = limit {
                    w = w.min(l);
                }
            }
            size(w, line_height)
        });
        (id, UiTextLayout { runs, font_size, line_height, ellipsis, full, font: style.font() })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut UiTextLayout,
        window: &mut Window,
        _: &mut App,
    ) -> Option<ShapedLine> {
        let full = layout.full.borrow().clone()?;
        let cut = layout.ellipsis.is_some() && full.width > bounds.size.width + px(0.5);
        if let Some(c) = &self.cut { c.set(cut); }
        match &layout.ellipsis {
            Some(suffix) if cut => {
                Some(truncated(&full, &layout.runs, suffix, layout.font_size, bounds.size.width, window))
            }
            _ => Some(full),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut UiTextLayout,
        line: &mut Option<ShapedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = line {
            let mut origin = bounds.origin;
            if self.optical && let Some(run) = layout.runs.first() {
                let ts = window.text_system().clone();
                let id = ts.resolve_font(&run.font);
                if let Some(cap) = cap_height(&ts, id, layout.font_size) {
                    let sf = window.scale_factor();
                    origin.y -= px((f32::from(line.ascent - line.descent - cap) / 2. * sf).round() / sf);
                }
            }
            if self.strut {
                let ts = window.text_system().clone();
                let id = ts.resolve_font(&layout.font);
                let (a, d) = (ts.ascent(id, layout.font_size), px(f32::from(ts.descent(id, layout.font_size)).abs()));
                origin.y += ((a - d) - (line.ascent - line.descent)) / 2.;
            }
            if self.end { origin.x += (bounds.size.width - line.width).max(px(0.)); }
            let _ = line.paint(origin, layout.line_height, TextAlign::Left, None, window, cx);
        }
    }
}

pub fn ui_para(text: impl Into<SharedString>) -> UiPara {
    UiPara { text: text.into(), inner: None }
}

pub struct UiPara {
    text: SharedString,
    inner: Option<StyledText>,
}

impl Element for UiPara {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = window.text_style();
        let runs = ui_runs(&self.text, &style, &[], style.color);
        self.inner.insert(StyledText::new(self.text.clone()).with_runs(runs)).request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(t) = &mut self.inner {
            t.prepaint(id, inspector_id, bounds, layout, window, cx)
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(t) = &mut self.inner {
            t.paint(id, inspector_id, bounds, layout, state, window, cx)
        }
    }
}

fn squircle_points(b: Bounds<Pixels>, radius: f32, i: f32) -> Vec<Point<Pixels>> {
    let (x, y) = (f32::from(b.left()) + i, f32::from(b.top()) + i);
    let (w, h) = (f32::from(b.size.width) - 2. * i, f32::from(b.size.height) - 2. * i);
    let r = (radius - i).max(0.).min(w / 2.).min(h / 2.);
    const N: usize = 24;
    let mut out = Vec::with_capacity(4 * (N + 1));
    for (cx, cy, ax, ay, bx, by) in [(x + w - r, y + r, 0., -1., 1., 0.), (x + w - r, y + h - r, 1., 0., 0., 1.), (x + r, y + h - r, 0., 1., -1., 0.), (x + r, y + r, -1., 0., 0., -1.)] {
        for k in 0..=N {
            let t = std::f32::consts::FRAC_PI_2 * k as f32 / N as f32;
            let (u, v) = (t.cos().max(0.).sqrt() * r, t.sin().max(0.).sqrt() * r);
            out.push(point(px(cx + u * ax + v * bx), px(cy + u * ay + v * by)));
        }
    }
    out
}

pub(crate) fn squircle_path(b: Bounds<Pixels>, radius: f32, i: f32, mut pb: PathBuilder) -> Option<Path> {
    if f32::from(b.size.width) <= 2. * i + 1. || f32::from(b.size.height) <= 2. * i + 1. || radius <= i { return None }
    let pts = squircle_points(b, radius, i);
    pb.move_to(pts[0]);
    for p in &pts[1..] { pb.line_to(*p); }
    pb.close();
    pb.build().ok()
}

pub fn squircle_surface(radius: f32, color: Hsla) -> Div {
    div().relative().child(canvas(|b, _, _| b, move |_, b, window, _| {
        if let Some(p) = squircle_path(b, radius, 0., PathBuilder::fill()) { window.paint_path(p, color); }
    }).absolute().inset_0())
}

pub fn squircle_outline(radius: f32, width: f32, color: Hsla) -> impl IntoElement {
    canvas(|b, _, _| b, move |_, b, window, _| {
        if let Some(p) = squircle_path(b, radius, width / 2., PathBuilder::stroke(px(width))) { window.paint_path(p, color); }
    }).absolute().inset_0()
}

pub(crate) fn tilde(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(&h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

pub fn crumb_ink() -> Hsla {
    let base = crate::design::color::muted_foreground();
    let cl = theme::note_glass_clarity();
    if cl > 0. {
        return theme::blend_hsla(base, crate::design::color::foreground(), if theme::dark() { 0.68 } else { 0.78 } * cl);
    }
    base
}
pub fn crumb_page() -> Hsla { crate::design::color::foreground() }

pub fn header_icon(id: &'static str, name: &'static str) -> crate::design::Button {
    crate::design::Button::ghost(id).icon(name).h(px(crate::app::HEADER_ACTIONS_H)).min_w(px(crate::app::HEADER_ACTIONS_H)).no_drag()
}

pub fn sidebar_opener(id: &'static str) -> crate::design::Button {
    if theme::traffic_lights() { crate::design::Button::ghost(id).icon("sidebar").no_drag() } else { header_icon(id, "sidebar") }
}

#[cfg(test)]
mod tooltip_warmup_tests {
    use super::{TIP_WARM_WINDOW, TooltipWarmup};
    use std::time::Duration;
    use web_time::Instant;

    #[test]
    fn sequential_warmup_opens_instantly_and_resets_after_leave() {
        let t0 = Instant::now();
        let mut w = TooltipWarmup::default();
        assert!(!w.is_warm(t0));
        w.hide(t0 + Duration::from_millis(100), false, false);
        assert!(!w.is_warm(t0 + Duration::from_millis(120)));
        w.reveal();
        assert!(w.is_warm(t0 + Duration::from_millis(300)));
        w.hide(t0 + Duration::from_millis(350), true, false);
        assert!(w.is_warm(t0 + Duration::from_millis(500)));
        assert!(!w.is_warm(t0 + Duration::from_millis(350) + TIP_WARM_WINDOW));
    }

    #[test]
    fn click_reset_and_touch_suppression_disable_warmup() {
        let t0 = Instant::now();
        let mut w = TooltipWarmup::default();
        w.reveal();
        w.hide(t0, true, true);
        assert!(!w.is_warm(t0 + Duration::from_millis(10)));
        w.reveal();
        w.touch_suppressed = true;
        assert!(!w.is_warm(t0 + Duration::from_millis(20)));
        w.touch_suppressed = false;
        assert!(w.is_warm(t0 + Duration::from_millis(20)));
        assert!(w.claim_hook());
        assert!(!w.claim_hook());
        w.clear_hook();
        assert!(w.claim_hook());
    }
}

#[cfg(test)]
mod cap_tests {
    use super::pick_cap;
    use gpui::{px, size};

    #[test]
    fn the_cap_height_comes_from_an_outline_only() {
        assert_eq!(pick_cap(Some(size(px(7.875), px(9.864))), px(10.4), px(9.864), px(13.535)), Some(px(9.864)));
        assert_eq!(pick_cap(Some(size(px(8.094), px(10.589))), px(10.8), px(10.6), px(14.219)), Some(px(10.589)));
        assert_eq!(pick_cap(Some(size(px(10.11), px(15.64))), px(10.11), px(10.03), px(12.67)), Some(px(10.03)));
        assert_eq!(pick_cap(Some(size(px(10.53), px(16.30))), px(10.53), px(0.), px(13.0)), None);
        assert_eq!(pick_cap(None, px(10.), px(10.03), px(12.67)), Some(px(10.03)));
    }
}

#[cfg(test)]
mod truncate_tests {
    use super::truncate_prefix_len;

    #[test]
    fn truncate_prefix_finds_longest_arabic_prefix() {
        let s = "العربية طويلة";
        let cut = truncate_prefix_len(s, |n| s[..n].chars().count() <= 5);
        assert_eq!(&s[..cut], "العرب");
        assert_eq!(truncate_prefix_len(s, |_| false), 0);
        assert_eq!(truncate_prefix_len(s, |_| true), s.len());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rtl_title_truncation_keeps_leading_words() {
        use gpui::{FontRun, PlatformTextSystem, px};
        let fonts = gpui_platform_apple::AppleTextSystem::new();
        let font_id = fonts.font_id(&gpui::font(".SystemUIFont")).unwrap();
        let text = "ملاحظات طويلة باللغة العربية في الشريط الجانبي";
        let full = fonts.layout_line(text, px(14.), &[FontRun { font_id, len: text.len() }]);
        let target = full.width / 2.;
        let cut = truncate_prefix_len(text, |end| {
            let s = format!("{}…", &text[..end]);
            fonts.layout_line(&s, px(14.), &[FontRun { font_id, len: s.len() }]).width <= target
        });
        assert!(cut > 0 && cut < text.len(), "cut={cut} of {}", text.len());
        let out = format!("{}…", &text[..cut]);
        let shaped = fonts.layout_line(&out, px(14.), &[FontRun { font_id, len: out.len() }]);
        assert!(shaped.width <= target, "{:?} > {:?}", shaped.width, target);
        assert!(out.starts_with("ملاحظات"), "{out:?}");
    }
}
