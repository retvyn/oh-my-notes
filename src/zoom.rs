use crate::app::Workspace;
use crate::themes;
use gpui::*;

actions!(workspace, [ZoomInText, ZoomOutText, ResetTextZoom]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-=", ZoomInText, None),
        KeyBinding::new("cmd-+", ZoomInText, None),
        KeyBinding::new("cmd--", ZoomOutText, None),
        KeyBinding::new("cmd-0", ResetTextZoom, None),
    ]);
}

impl Workspace {
    pub fn zoom_text(&mut self, up: Option<bool>, cx: &mut Context<Self>) {
        let body = themes::active().num("page.size");
        let pt = themes::doc_size_pt(&crate::settings::prefs().doc_size, body);
        let next = match up { Some(up) => themes::doc_zoom_step(pt, body, up), None => body };
        let pct = (next / body * 100.).round() as u32;
        if next != pt {
            if let Some(ed) = &self.editor {
                ed.update(cx, |e, _| e.start_zoom(pt, next));
            }
            self.set_doc_size_soon(themes::doc_pref_for(next, body), cx);
        }
        match &self.editor {
            Some(ed) => ed.update(cx, |e, cx| e.show_zoom_badge(pct, cx)),
            None => self.show_toast(&format!("{pct}%"), cx),
        }
    }
}
