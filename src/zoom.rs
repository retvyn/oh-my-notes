use crate::app::Workspace;
use crate::themes;
use gpui::*;
use std::rc::Rc;

actions!(workspace, [ZoomInText, ZoomOutText, ResetTextZoom]);

pub(crate) fn key_bindings() -> [KeyBinding; 4] {
    [
        KeyBinding::new("cmd-=", ZoomInText, None),
        KeyBinding::new("cmd-+", ZoomInText, None),
        KeyBinding::new("cmd--", ZoomOutText, None),
        KeyBinding::new("cmd-0", ResetTextZoom, None),
    ]
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

pub fn pinch_area(on_pinch: impl Fn(&PinchEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let on_pinch = Rc::new(on_pinch);
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let on_pinch = on_pinch.clone();
            window.on_mouse_event(move |ev: &PinchEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    cx.stop_propagation();
                    on_pinch(ev, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl Workspace {
    pub fn zoom_text(&mut self, up: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_masonry_viewer() {
            self.zoom_masonry_viewer(up, window, cx);
            return;
        }
        if self.zoom_avatar_crop(up, cx) {
            return;
        }
        if let Some(ed) = self.visible_editors().into_iter().find(|e| e.read(cx).has_lightbox()) {
            ed.update(cx, |e, cx| e.zoom_lightbox(up, cx));
            return;
        }
        if let Some(board) = self.editor.as_ref().and_then(|e| e.read(cx).board_view()) {
            board.update(cx, |b, cx| match up {
                Some(true) => b.zoom_in(cx),
                Some(false) => b.zoom_out(cx),
                None => b.reset_zoom(cx),
            });
            return;
        }
        self.zoom_doc(up, cx);
    }

    pub(crate) fn zoom_doc(&mut self, up: Option<bool>, cx: &mut Context<Self>) {
        if self.has_masonry_viewer()
            || self.avatar_crop.is_some()
            || self.visible_editors().into_iter().any(|e| e.read(cx).has_lightbox())
        {
            return;
        }
        let body = themes::active().num("page.size");
        let pt = themes::doc_size_pt(&crate::settings::prefs().doc_size, body);
        let next = match up { Some(up) => themes::doc_zoom_step(pt, body, up), None => body };
        let pct = (next / body * 100.).round() as u32;
        let target = self
            .editor
            .as_ref()
            .filter(|e| !e.read(cx).board_open())
            .cloned()
            .or_else(|| self.visible_editors().into_iter().find(|e| !e.read(cx).board_open()));
        if next != pt {
            if let Some(ed) = &target {
                ed.update(cx, |e, _| e.start_zoom(pt, next));
            }
            self.set_doc_size_soon(themes::doc_pref_for(next, body), cx);
        }
        match &target {
            Some(ed) => ed.update(cx, |e, cx| e.show_zoom_badge(pct, cx)),
            None => self.show_toast(&format!("{pct}%"), cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::key_bindings;
    use gpui::{KeyContext, Keymap, Keystroke};

    #[test]
    fn lightbox_zoom_bindings_take_precedence_over_doc_zoom() {
        let mut all = key_bindings().to_vec();
        all.extend(crate::editor::image::key_bindings());
        let keymap = Keymap::new(all);

        let lb_ctx = [
            KeyContext::parse("Workspace").unwrap(),
            KeyContext::parse("Editor").unwrap(),
            KeyContext::parse("Lightbox").unwrap(),
        ];
        for (stroke, want) in [
            ("cmd-=", "image_viewer::LbZoomIn"),
            ("cmd-+", "image_viewer::LbZoomIn"),
            ("cmd--", "image_viewer::LbZoomOut"),
            ("cmd-0", "image_viewer::LbToggle"),
        ] {
            let input = [Keystroke::parse(stroke).unwrap()];
            let (matched, _) = keymap.bindings_for_input(&input, &lb_ctx);
            assert_eq!(
                matched.first().map(|b| b.action().name()),
                Some(want),
                "in Lightbox context {stroke} must bind to {want}, got {:?}",
                matched.iter().map(|b| b.action().name()).collect::<Vec<_>>()
            );
        }

        let ed_ctx = [
            KeyContext::parse("Workspace").unwrap(),
            KeyContext::parse("Editor").unwrap(),
        ];
        for (stroke, want) in [
            ("cmd-=", "workspace::ZoomInText"),
            ("cmd-+", "workspace::ZoomInText"),
            ("cmd--", "workspace::ZoomOutText"),
            ("cmd-0", "workspace::ResetTextZoom"),
        ] {
            let input = [Keystroke::parse(stroke).unwrap()];
            let (matched, _) = keymap.bindings_for_input(&input, &ed_ctx);
            assert_eq!(
                matched.first().map(|b| b.action().name()),
                Some(want),
                "in Editor context {stroke} must bind to {want}, got {:?}",
                matched.iter().map(|b| b.action().name()).collect::<Vec<_>>()
            );
        }
    }
}
