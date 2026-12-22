use crate::app::Workspace;
use crate::ui::{format_date, format_relative};
use gpui::{prelude::FluentBuilder, *};

#[derive(Clone, Debug, PartialEq)]
pub struct DocInfo {
    pub created: u64,
    pub modified: u64,
    pub words: usize,
    pub chars: usize,
    pub size: u64,
    pub path: Option<std::path::PathBuf>,
    pub local: bool,
    pub place: String,
}

pub use fdl_core::doc_stats::{char_count, doc_text, word_count};

pub fn format_size(n: u64) -> String {
    const K: f64 = 1024.;
    let f = n as f64;
    if f < K {
        format!("{n} B")
    } else if f < K * K {
        format!("{:.2} KB", f / K)
    } else if f < K * K * K {
        format!("{:.2} MB", f / K / K)
    } else {
        format!("{:.2} GB", f / K / K / K)
    }
}

impl Workspace {
    pub fn open_doc_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush(cx);
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else { return };
        let Some(meta) = self.entries.iter().find(|e| e.id == id).map(|e| e.meta.clone()) else { return };
        let doc = ed.read(cx).core.committed_doc().into_owned();
        let text = doc_text(&doc);
        self.doc_info = Some(DocInfo {
            created: fdl_core::doc_stats::created(meta.created, doc.props.as_deref()),
            modified: meta.modified,
            words: word_count(&text),
            chars: char_count(&text),
            size: self.store.size_of(&id, &doc),
            path: self.store.file_path(&id).or_else(|| self.store.local_path(&id)),
            local: meta.local(),
            place: self.entries.iter().find(|e| e.id == id).map(|e| self.folder_name(&e.top)).unwrap_or_default(),
        });
        self.doc_menu = false;
        self.doc_sub = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn render_doc_info(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let info = self.doc_info.clone()?;
        let g = crate::design::geo();
        let (lh, sec_lh) = (crate::design::text::primary_line(), crate::design::text::secondary_line());
        let grow = (g.text - 13.).max(0.) * 2.;
        let section = |title: &'static str| {
            div().text_size(px(g.text)).line_height(px(lh)).font_weight(FontWeight::MEDIUM).text_color(crate::design::color::foreground()).child(crate::ui::ui_text(title).optical())
        };
        let labels = ["创建时间", "最近修改", "总字数", "总字符数", "大小"].map(crate::settings::text);
        let label_w = labels.iter().map(|l| {
            let run = TextRun { len: l.len(), font: font(crate::theme::ui_family()), color: crate::design::color::muted_foreground(), background_color: None, underline: None, strikethrough: None };
            f32::from(window.text_system().shape_line(SharedString::from(*l), px(g.text), &[run], None).width)
        }).fold(0., f32::max).ceil();
        let tile = |label: &'static str, value: String, big: bool| {
            div()
                .w(px(278.))
                .h(px(if big { 44. + grow } else { 40. + grow }))
                .pl(px(crate::design::space::S4))
                .flex()
                .items_center()
                .gap(px(crate::design::space::S4))
                .rounded(px(crate::design::R))
                .bg(crate::design::color::muted())
                .child(div().flex_none().w(px(label_w)).text_size(px(g.text)).line_height(px(lh)).text_color(crate::design::color::muted_foreground()).child(crate::ui::ui_text(label).optical()))
                .child(
                    div()
                        .text_size(px(if big { g.text + 6. } else { g.text }))
                        .line_height(px(if big { g.text + 13. } else { lh }))
                        .when(big, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .font_features(crate::design::text::tabular_nums())
                        .text_color(crate::design::color::foreground())
                        .child(crate::ui::ui_text(value).optical()),
                )
        };
        let grid = |tiles: Vec<Div>| div().mt(px(crate::design::space::S3)).flex().flex_wrap().gap_x(px(crate::design::space::S3)).gap_y(px(crate::design::space::S2)).children(tiles);
        let close = cx.listener(|w, _, _, cx| {
            w.doc_info = None;
            cx.notify();
        });
        let ws = cx.entity().downgrade();
        let modal = crate::design::Dialog::new("doc-info")
            .keys(&self.dialog_focus, move |_, cx| { let _ = ws.update(cx, |w, cx| { w.doc_info = None; cx.notify(); }); }, None::<fn(&mut Window, &mut App)>)
            .w(px(840.)).h(px(562.))
            .p_0()
            .gap_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(close)
            .child(
                div()
                    .flex_none()
                    .h(px(72.))
                    .px(px(24.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(crate::design::color::border())
                    .child(div().text_size(px(g.text + 3.)).line_height(px(g.text + 9.)).child(crate::ui::ui_text(crate::settings::tr("文档信息", "Document information")).optical())),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div().flex_none().w(px(224.)).h_full().pt(px(12.)).px(px(12.)).border_r_1().border_color(crate::design::color::border()).child(
                            crate::design::Button::ghost("doc-info-nav").sized(crate::design::ButtonSize::Sm).w_full().justify_start().icon("list").label(crate::settings::text("信息与数据")).selected(true),
                        ),
                    )
                    .child(
                        div()
                            .id("doc-info-body")
                            .flex_1()
                            .min_w_0()
                            .p(px(24.))
                            .flex()
                            .flex_col()
                            .child(section(crate::settings::text("概览")))
                            .child(grid(vec![
                                tile(crate::settings::text("创建时间"), format_date(info.created), false),
                                tile(crate::settings::text("最近修改"), format_relative(info.modified), false),
                            ]))
                            .child(div().mt(px(24.)).child(section(crate::settings::text("文档统计"))))
                            .child(grid(vec![
                                tile(crate::settings::text("总字数"), info.words.to_string(), true),
                                tile(crate::settings::text("总字符数"), info.chars.to_string(), true),
                                tile(crate::settings::text("大小"), format_size(info.size), true),
                            ]))
                            .child(div().mt(px(24.)).child(section(crate::settings::tr("存储位置", "Location"))))
                            .when_some(info.path.clone(), |d, path| d.child(div().mt(px(crate::design::space::S3)).w(px(568.)).px(px(crate::design::space::S4)).py(px(crate::design::space::S3)).rounded(px(crate::design::R)).bg(crate::design::color::muted())
                                .flex().items_center().gap(px(12.))
                                .child(div().flex_1().min_w_0().flex().flex_col()
                                    .child(div().text_size(px(g.text)).line_height(px(lh)).text_color(crate::design::color::foreground()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::ui::tilde(&path)))
                                    .child(div().text_size(px(g.text_xs)).line_height(px(sec_lh)).text_color(crate::design::color::muted_foreground())
                                        .child(if info.local { crate::settings::tr("单独打开的文件：在原位置编辑，改动直接写回这个文件", "Opened on its own: edited where it is, changes go straight back to this file").to_string() }
                                            else { crate::localized_format!("在「{}」文件夹里：改动直接写入这个文件", "In the “{}” folder: changes go straight into this file", info.place) })))
                                .when(crate::local_folders::can_reveal(), |d| d.child(crate::design::Button::outline("doc-info-reveal").sized(crate::design::ButtonSize::Sm).label(crate::local_folders::show_in_files())
                                    .on_click(move |_, _, cx| cx.reveal_path(&path)))))),
                    ),
            );
        Some(
            deferred(
                crate::design::scrim()
                    .id("doc-info-mask")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| {
                            w.doc_info = None;
                            cx.notify();
                        }),
                    )
                    .child(modal),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::format_size;

    #[test]
    fn sizes_read_as_the_finder_says() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1_898_000), "1.81 MB");
    }
}
