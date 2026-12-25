use super::core::{self, Pos};
use super::math;
use super::table::{CellSel, CellSelKind};
use super::text::{RichTextElement, TextSpec};
use super::view::{Editor, EditorEvent};
use crate::input::{TextField, TextFieldEvent};
use crate::model::{Align, Block, BlockId, BlockKind, InlineKind, Marks, RichText};
use crate::editor_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

pub const CODE_CAPTION: &str = "代码块";

pub fn code_name(caption: Option<&str>, _lang: &str) -> String {
    match caption.filter(|c| !c.trim().is_empty()) {
        Some(c) => c.to_string(),
        None => crate::settings::text(CODE_CAPTION).into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptionKind {
    Code,
    Image,
    Table,
}

pub(super) fn table_caption_placeholder() -> &'static str {
    crate::settings::tr("输入表格标题", "Table caption")
}

fn caption_text(b: &Block) -> Option<(CaptionKind, String)> {
    match &b.kind {
        BlockKind::Code { caption, .. } => Some((CaptionKind::Code, caption.as_deref().filter(|c| !c.trim().is_empty()).unwrap_or_default().to_string())),
        BlockKind::Image { caption, .. } => Some((CaptionKind::Image, caption.clone().unwrap_or_default())),
        BlockKind::Table(t) => Some((CaptionKind::Table, t.caption.clone().unwrap_or_default())),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CaptionPart { Text(String), Math(String) }

pub(super) fn caption_parts(src: &str) -> Vec<CaptionPart> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    let mut prev_close = usize::MAX;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && chars.get(i + 1) == Some(&'$') {
            text.push('$');
            i += 2;
            continue;
        }
        if c == '$' && chars.get(i + 1).is_some_and(|n| *n != '$') && (i == 0 || chars[i - 1] != '$' || prev_close == i) {
            let mut j = i + 1;
            let mut close = None;
            while j < chars.len() {
                match chars[j] {
                    '\n' => break,
                    '\\' if chars.get(j + 1) == Some(&'$') => { j += 2; continue }
                    '$' => { close = Some(j); break }
                    _ => {}
                }
                j += 1;
            }
            if let Some(j) = close
                && !chars[i + 1..j].iter().all(|c| c.is_whitespace())
            {
                if !text.is_empty() { out.push(CaptionPart::Text(std::mem::take(&mut text))); }
                out.push(CaptionPart::Math(chars[i + 1..j].iter().collect()));
                prev_close = j + 1;
                i = j + 1;
                continue;
            }
        }
        text.push(c);
        i += 1;
    }
    if !text.is_empty() { out.push(CaptionPart::Text(text)); }
    out
}

pub(super) fn caption_rich(src: &str) -> RichText {
    let mut text = RichText::default();
    for part in caption_parts(src) {
        match part {
            CaptionPart::Text(s) => if !s.is_empty() { text.push(&s, Marks::default()) },
            CaptionPart::Math(source) => text.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(source))), ..Default::default() }),
        }
    }
    text
}

fn caption_placeholder(kind: CaptionKind) -> &'static str {
    match kind {
        CaptionKind::Code => "请输入代码块名称",
        CaptionKind::Image => "输入图片描述",
        CaptionKind::Table => table_caption_placeholder(),
    }
}

fn caption_spec() -> TextSpec {
    let mut spec = TextSpec::body();
    spec.size = 13.;
    spec.line_height = 20.;
    spec.weight = FontWeight::LIGHT;
    spec.color = Theme::caption();
    spec.wrap = true;
    spec.doc_font = false;
    spec.caption_math = true;
    spec
}

fn caption_label(id: BlockId, text: &str) -> RichTextElement {
    RichTextElement {
        id,
        text: caption_rich(text),
        spec: caption_spec(),
        align: Align::Center,
        placeholder: None,
        placeholder_color: None,
        placeholder_dx: 0.,
        selection: None,
        caret: None,
        caret_row_end: false,
        marked: None,
        cache: Default::default(),
        show_caret: false,
        block_caret: false,
        line_select: false,
        highlight: None,
        found: vec![],
        spelling: vec![],
        comments: vec![],
        eq_counter: 0,
        button_edit: None,
        scroll: None,
        fit_content: false,
        inert: false,
        glide: None,
    }
}

pub(super) fn captions_in(b: &Block) -> Vec<(BlockId, CaptionKind, String)> {
    fn walk(b: &Block, out: &mut Vec<(BlockId, CaptionKind, String)>) {
        if let Some((kind, t)) = caption_text(b) {
            out.push((b.id, kind, t));
        }
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                cell.blocks.iter().for_each(|c| walk(c, out));
            }
        }
        b.children.iter().for_each(|c| walk(c, out));
    }
    let mut out = vec![];
    if super::render::flattens(b) {
        out.extend(caption_text(b).map(|(k, t)| (b.id, k, t)));
    } else {
        walk(b, &mut out);
    }
    out
}

impl Editor {
    pub(super) fn ensure_captions(&mut self, found: Vec<(BlockId, CaptionKind, String)>, window: &mut Window, cx: &mut Context<Self>) {
        for (id, kind, text) in found {
            if let Some((f, _)) = self.captions.get(&id) {
                if f.read(cx).text != text && !f.read(cx).focus_handle(cx).is_focused(window) {
                    f.update(cx, |f, cx| f.set_text(&text, cx));
                }
                continue;
            }
            let f = cx.new(|cx| {
                let mut f = TextField::new(caption_placeholder(kind), cx);
                f.color = Theme::caption();
                f.size = 13.;
                f.line_height = if kind == CaptionKind::Code { 30. } else { 20. };
                if kind == CaptionKind::Code {
                    f.blur_placeholder = Some(CODE_CAPTION.into());
                } else {
                    f.align = Align::Center;
                    f.wrap = true;
                }
                f.set_text(&text, cx);
                f
            });
            let mut subs = vec![cx.subscribe_in(&f, window, move |e, _, ev: &TextFieldEvent, window, cx| e.on_caption_event(id, ev, window, cx))];
            if kind == CaptionKind::Code {
                let fh = f.read(cx).focus_handle(cx);
                let field_focus = f.clone();
                subs.push(cx.on_focus(&fh, window, move |_, _, cx| {
                    field_focus.update(cx, |_, cx| cx.notify());
                }));
                let field_blur = f.clone();
                subs.push(cx.on_blur(&fh, window, move |e, _, cx| {
                    let blank = field_blur.read(cx).text.trim().is_empty();
                    let nonempty = !field_blur.read(cx).text.is_empty();
                    if blank && nonempty {
                        field_blur.update(cx, |f, cx| f.set_text("", cx));
                        if let Some(BlockKind::Code { caption, .. }) = e.core.block_mut(id).map(|b| &mut b.kind)
                            && caption.is_some()
                        {
                            *caption = None;
                            e.core.dirty = false;
                            cx.emit(EditorEvent::Changed);
                        }
                    } else {
                        field_blur.update(cx, |_, cx| cx.notify());
                    }
                    cx.notify();
                }));
            }
            self.captions.insert(id, (f, subs));
        }
    }

    fn caption_kind(&self, id: BlockId) -> Option<CaptionKind> {
        caption_text(self.core.block(id)?).map(|(k, _)| k)
    }

    pub(super) fn caption_field(&self, id: BlockId) -> Option<Entity<TextField>> {
        self.captions.get(&id).map(|(f, _)| f.clone())
    }

    pub(super) fn caption_is_editing(&self, id: BlockId) -> bool {
        !self.read_only && self.caption_editing == Some(id)
    }

    pub(super) fn caption_view(&self, id: BlockId, kind: CaptionKind, width: f32, cx: &mut Context<Self>) -> AnyElement {
        if self.caption_is_editing(id)
            && let Some(f) = self.caption_field(id) {
                return div().w(px(width)).flex().child(f).into_any_element();
        }
        let text = self.core.block(id).and_then(caption_text).map_or_else(String::new, |(_, t)| t);
        if text.trim().is_empty()
            && let Some(f) = self.caption_field(id) {
                return div().w(px(width)).flex().child(f).into_any_element();
        }
        let content = if text.trim().is_empty() {
            div().w(px(width)).text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::LIGHT).text_color(Theme::caption())
                .text_center().child(caption_placeholder(kind).to_string()).into_any_element()
        } else {
            let parts = caption_parts(&text);
            let readable = parts.iter().all(|p| match p {
                CaptionPart::Math(src) => math::valid(src),
                CaptionPart::Text(_) => true,
            });
            if readable {
                div().w(px(width)).flex().flex_col().child(caption_label(id, &text)).into_any_element()
            } else {
                div().w(px(width)).text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::LIGHT).text_color(Theme::caption())
                    .text_center().child(text.clone()).into_any_element()
            }
        };
        div()
            .w(px(width))
            .when(!self.read_only, |d| d.on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                cx.stop_propagation();
                e.focus_caption(id, kind, window, cx);
            })))
            .child(content)
            .into_any_element()
    }

    pub(super) fn focus_caption(&mut self, id: BlockId, kind: CaptionKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only { return }
        self.core.clear_block_sel();
        self.menu = None;
        if kind == CaptionKind::Image {
            self.edit_caption(id, window, cx);
        }
        if let Some(f) = self.caption_field(id) {
            f.update(cx, |f, cx| f.caret_to_end(cx));
            window.focus(&f.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn on_caption_event(&mut self, id: BlockId, ev: &TextFieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.caption_kind(id);
        match ev {
            TextFieldEvent::Changed => {
                let Some((f, _)) = self.captions.get(&id) else { return };
                let text = f.read(cx).text.clone();
                self.core.checkpoint(core::EditKind::Typing);
                if let Some(b) = self.core.block_mut(id) {
                    match &mut b.kind {
                        BlockKind::Code { caption, .. } => *caption = (!text.trim().is_empty()).then_some(text),
                        BlockKind::Image { caption, .. } => *caption = Some(text),
                        BlockKind::Table(t) => t.caption = (!text.is_empty()).then_some(text),
                        _ => {}
                    }
                }
                self.core.dirty = false;
                cx.emit(EditorEvent::Changed);
                cx.notify();
            }
            TextFieldEvent::Submit | TextFieldEvent::Down | TextFieldEvent::Cancel if kind == Some(CaptionKind::Code) => {
                window.focus(&self.focus, cx);
                self.core.clear_block_sel();
                self.core.cell_sel = None;
                self.core.set_single_sel(core::Selection::caret(Pos::new(id, 0)));
                self.changed(window, cx);
            }
            TextFieldEvent::BackspaceEmpty if kind == Some(CaptionKind::Code) => {}
            TextFieldEvent::Submit if kind == Some(CaptionKind::Table) => {
                window.focus(&self.focus, cx);
                self.core.clear_block_sel();
                self.core.select_cells(CellSel { table: id, anchor: (0, 0), head: (0, 0), kind: CellSelKind::Range });
                self.changed(window, cx);
            }
            TextFieldEvent::Cancel | TextFieldEvent::Up | TextFieldEvent::BackspaceEmpty if kind == Some(CaptionKind::Table) => {
                window.focus(&self.focus, cx);
                self.core.select_block(id);
                self.toolbar_hidden = true;
                self.changed(window, cx);
            }
            TextFieldEvent::Submit => {
                window.focus(&self.focus, cx);
                let nid = self.core.insert_paragraph_after(id);
                self.core.clear_block_sel();
                self.core.cell_sel = None;
                self.core.set_single_sel(core::Selection::caret(Pos::new(nid, 0)));
                self.changed(window, cx);
            }
            TextFieldEvent::Cancel | TextFieldEvent::Up | TextFieldEvent::BackspaceEmpty => {
                window.focus(&self.focus, cx);
                self.core.select_block(id);
                self.toolbar_hidden = true;
                self.changed(window, cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptionKind, CaptionPart, caption_parts, caption_rich, captions_in};
    use crate::model::*;

    #[test]
    fn captions_split_text_and_inline_formulas() {
        assert_eq!(
            caption_parts("图 1 $x^2$ 示意"),
            vec![CaptionPart::Text("图 1 ".into()), CaptionPart::Math("x^2".into()), CaptionPart::Text(" 示意".into())]
        );
        assert_eq!(caption_parts("$a$$b$"), vec![
            CaptionPart::Math("a".into()), CaptionPart::Math("b".into())
        ]);
        assert_eq!(caption_parts("价格 \\$5 和 $x$"), vec![
            CaptionPart::Text("价格 $5 和 ".into()), CaptionPart::Math("x".into())
        ]);
    }

    #[test]
    fn only_single_line_inline_dollars_are_formulas() {
        assert_eq!(caption_parts("a $$b$$ c"), vec![CaptionPart::Text("a $$b$$ c".into())], "$$ 不是行内公式");
        assert_eq!(caption_parts("未闭合 $x"), vec![CaptionPart::Text("未闭合 $x".into())]);
        assert_eq!(caption_parts("跨行 $x\ny$"), vec![CaptionPart::Text("跨行 $x\ny$".into())], "公式不跨行");
        assert_eq!(caption_parts("空 $$ 对"), vec![CaptionPart::Text("空 $$ 对".into())]);
    }

    #[test]
    fn rich_caption_keeps_text_and_equation_sources() {
        let rich = caption_rich("图 1 $x^2$ 示意");
        let inlines: Vec<_> = rich.spans().filter_map(|(_, m)| m.inline.as_ref().and_then(|i| i.equation().map(str::to_string))).collect();
        assert_eq!(inlines, vec!["x^2".to_string()]);
        assert_eq!(rich.text, "图 1 \u{fffc} 示意");
        assert!(rich.runs.iter().map(|r| r.len).sum::<usize>() == rich.text.len());
        assert!(!super::math::valid("x^"));
        assert!(super::math::valid("x^2"));
    }

    #[test]
    fn captions_cover_tables_and_their_cells() {
        let image = Block::new(
            BlockKind::Image { src_kind: "src".into(), src: "a.png".into(), width: None, height: None, caption: Some("图注".into()), crop: None, share: None },
            RichText::default(),
        );
        let mut cell = TableCell::empty();
        cell.blocks = vec![image];
        let table = Block::new(
            BlockKind::Table(Table { col_widths: vec![100.], header_rows: 0, header_col: false, caption: Some("表注".into()), rows: vec![vec![cell]], nowrap: vec![] }),
            RichText::default(),
        );
        let found = captions_in(&table);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].1, found[0].2.as_str()), (CaptionKind::Table, "表注"));
        assert_eq!((found[1].1, found[1].2.as_str()), (CaptionKind::Image, "图注"));
        let bare = Block::new(
            BlockKind::Table(Table { col_widths: vec![100.], header_rows: 0, header_col: false, caption: None, rows: vec![vec![TableCell::empty()]], nowrap: vec![] }),
            RichText::default(),
        );
        assert_eq!(captions_in(&bare), vec![(bare.id, CaptionKind::Table, String::new())]);
    }

    #[test]
    fn code_name_defaults_to_code_block_not_language() {
        let fallback = crate::settings::text(super::CODE_CAPTION);
        assert_eq!(super::code_name(None, "Plain Text"), fallback);
        assert_eq!(super::code_name(None, "Rust"), fallback);
        assert_eq!(super::code_name(Some(""), "Python"), fallback);
        assert_eq!(super::code_name(Some("   \t "), "JavaScript"), fallback);
        assert_eq!(super::code_name(Some("main.rs"), "Rust"), "main.rs");
    }

    #[test]
    fn code_captions_start_empty_for_unset_and_whitespace() {
        let bare = Block::new(
            BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true },
            RichText::plain("fn main() {}"),
        );
        let blank = Block::new(
            BlockKind::Code { lang: "Python".into(), caption: Some("   ".into()), wrap: false, show_code: false, raw: false, lines: true },
            RichText::plain("print(1)"),
        );
        let named = Block::new(
            BlockKind::Code { lang: "Go".into(), caption: Some("server.go".into()), wrap: false, show_code: false, raw: false, lines: true },
            RichText::plain("package main"),
        );
        assert_eq!(captions_in(&bare), vec![(bare.id, CaptionKind::Code, String::new())]);
        assert_eq!(captions_in(&blank), vec![(blank.id, CaptionKind::Code, String::new())]);
        assert_eq!(captions_in(&named), vec![(named.id, CaptionKind::Code, "server.go".into())]);
    }
}
