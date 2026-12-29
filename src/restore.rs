use crate::app::Workspace;
use crate::quick_note::Frame;
use gpui::*;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

const DELAY: std::time::Duration = std::time::Duration::from_millis(1000);
const CARETS_MAX: usize = 200;

#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
struct Tree {
    #[serde(default, skip_serializing_if = "Vec::is_empty")] expanded: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] folded_tops: Vec<String>,
    #[serde(default)] folded: [bool; 3],
}

impl Tree {
    fn of(w: &Workspace) -> Tree {
        let mut expanded: Vec<String> = w.expanded.iter().filter(|id| w.entries.iter().any(|e| &e.id == *id)).cloned().collect();
        let mut folded_tops: Vec<String> = w.folded_tops.iter().cloned().collect();
        expanded.sort(); folded_tops.sort();
        Tree { expanded, folded_tops, folded: w.folded }
    }
}

fn remember_caret(carets: &mut Vec<(String, [u32; 4])>, id: &str, at: Option<[u32; 4]>) {
    carets.retain(|(d, _)| d != id);
    if let Some(at) = at { carets.insert(0, (id.to_string(), at)); }
    carets.truncate(CARETS_MAX);
}

fn set_hash<'a>(items: impl Iterator<Item = &'a String>) -> u64 {
    items.map(|s| { let mut h = std::hash::DefaultHasher::new(); s.hash(&mut h); h.finish() }).fold(0u64, |a, b| a.wrapping_add(b))
}

impl Workspace {
    pub(crate) fn restore_tree(&mut self) -> bool {
        if self.frame != Frame::Main { return false }
        let Some(tree) = self.store.settings().sidebar_tree.and_then(|v| serde_json::from_value::<Tree>(v).ok()) else { return false };
        self.expanded = tree.expanded.into_iter().collect();
        self.folded_tops = tree.folded_tops.into_iter().collect();
        self.folded = tree.folded;
        true
    }

    pub(crate) fn saved_caret(&self, id: &str) -> Option<[u32; 4]> {
        self.store.settings().carets.into_iter().find(|(d, _)| d == id).map(|(_, c)| c)
    }

    pub(crate) fn note_place(&mut self, cx: &mut Context<Self>) {
        if self.tabs.window_closed || self.starting() { return }
        let mut h = std::hash::DefaultHasher::new();
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) {
            let e = ed.read(cx);
            id.hash(&mut h);
            e.scroll_top().map(|(ix, y)| (ix, y.to_bits())).hash(&mut h);
            let s = e.core.sel;
            (s.anchor.block.0, s.anchor.offset, s.head.block.0, s.head.offset).hash(&mut h);
        }
        if self.frame == Frame::Main {
            (set_hash(self.expanded.iter()), set_hash(self.folded_tops.iter()), self.folded).hash(&mut h);
        }
        let now = h.finish();
        let was = self.place_seen.replace(now);
        if was.is_none() || was == Some(now) { return }
        self.place_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let _ = this.update(cx, |w, cx| w.save_place(cx));
        }));
    }

    pub(crate) fn save_caret_for(&mut self, id: &str, at: Option<[u32; 4]>) {
        if self.starting() { return }
        let mut s = self.store.settings();
        let before = s.carets.clone();
        remember_caret(&mut s.carets, id, at);
        if s.carets == before { return }
        if let Err(e) = self.store.save_settings(&s) { crate::logging::write(&format!("Could not save the window's place: {e:#}")); }
    }

    pub(crate) fn save_place(&mut self, cx: &mut Context<Self>) {
        self.place_task = None;
        if self.starting() { return }
        for (id, ed) in self.parked_pages_open() { self.store.remember_scroll(&id, ed.read(cx).scroll_top()); }
        if let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) { self.store.remember_scroll(&id, ed.read(cx).scroll_top()); }
        self.flush_view_state();
        let mut s = self.store.settings();
        let before = (s.carets.clone(), s.sidebar_tree.clone());
        let mut pages = self.parked_pages_open();
        if let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) { pages.push((id, ed)); }
        for (id, ed) in pages { let at = ed.read(cx).caret_place(); remember_caret(&mut s.carets, &id, at); }
        if self.frame == Frame::Main && !self.tabs.window_closed && !self.entries.is_empty() { s.sidebar_tree = serde_json::to_value(Tree::of(self)).ok(); }
        if (s.carets.clone(), s.sidebar_tree.clone()) == before { return }
        if let Err(e) = self.store.save_settings(&s) { crate::logging::write(&format!("Could not save the window's place: {e:#}")); }
    }
}

#[cfg(test)]
mod tests {
    use super::{CARETS_MAX, Tree, remember_caret, set_hash};

    #[test]
    fn carets_most_recent_first_and_capped() {
        let mut c = vec![];
        for i in 0..(CARETS_MAX + 5) { remember_caret(&mut c, &format!("d{i}"), Some([0, i as u32, 0, i as u32])); }
        assert_eq!(c.len(), CARETS_MAX);
        assert_eq!(c[0].0, format!("d{}", CARETS_MAX + 4));
        remember_caret(&mut c, "d100", Some([1, 2, 3, 4]));
        assert_eq!(c[0], ("d100".to_string(), [1, 2, 3, 4]));
        assert_eq!(c.iter().filter(|(d, _)| d == "d100").count(), 1);
        remember_caret(&mut c, "d100", None);
        assert!(c.iter().all(|(d, _)| d != "d100"));
    }

    #[test]
    fn set_hash_ignores_order() {
        let a = ["x".to_string(), "y".to_string(), "z".to_string()];
        let b = ["z".to_string(), "x".to_string(), "y".to_string()];
        assert_eq!(set_hash(a.iter()), set_hash(b.iter()));
        assert_ne!(set_hash(a.iter()), set_hash(a[..2].iter()));
    }

    #[test]
    fn tree_round_trips_and_reads_old_settings() {
        let t = Tree { expanded: vec!["a".into()], folded_tops: vec!["k".into()], folded: [true, false, false] };
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(serde_json::from_value::<Tree>(v).unwrap(), t);
        let s: crate::store::Settings = serde_json::from_str(r#"{"sidebar_width": 260}"#).unwrap();
        assert!(s.sidebar_tree.is_none() && s.carets.is_empty());
        let s: crate::store::Settings = serde_json::from_str(r#"{"carets": [["doc", [1, 2, 1, 5]]]}"#).unwrap();
        assert_eq!(s.carets, vec![("doc".to_string(), [1, 2, 1, 5])]);
    }
}
