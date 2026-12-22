use crate::app::{RowMenu, Workspace};
use gpui::*;

pub fn tree_step(depths: &[usize], at: Option<usize>, key: &str, opens: impl Fn(usize) -> bool, open: impl Fn(usize) -> bool) -> Option<Result<usize, bool>> {
    let n = depths.len();
    if n == 0 { return None }
    let Some(i) = at.filter(|&i| i < n) else {
        return matches!(key, "down" | "up" | "home" | "end" | "pagedown" | "pageup" | "right" | "left")
            .then_some(Ok(if key == "end" || key == "up" { n - 1 } else { 0 }));
    };
    const PAGE: usize = 10;
    Some(match key {
        "down" => Ok((i + 1).min(n - 1)),
        "up" => Ok(i.saturating_sub(1)),
        "home" => Ok(0),
        "end" => Ok(n - 1),
        "pagedown" => Ok((i + PAGE).min(n - 1)),
        "pageup" => Ok(i.saturating_sub(PAGE)),
        "right" if opens(i) && !open(i) => Err(true),
        "right" if opens(i) => Ok(if i + 1 < n && depths[i + 1] > depths[i] { i + 1 } else { i }),
        "right" => Ok(i),
        "left" if opens(i) && open(i) => Err(false),
        "left" => Ok((0..i).rev().find(|&j| depths[j] < depths[i]).unwrap_or(i)),
        _ => return None,
    })
}

pub(crate) fn sibling_scope(rows: &[(String, usize)], at: usize) -> Vec<String> {
    let Some((id, depth)) = rows.get(at) else { return vec![] };
    let depth = *depth;
    if crate::shared_store::top_of_row(id).is_some() {
        let rest = &rows[at + 1..];
        let end = rest.iter().position(|(_, d)| *d <= depth).unwrap_or(rest.len());
        return rest[..end]
            .iter()
            .filter(|(r, d)| *d == depth + 1 && crate::shared_store::top_of_row(r).is_none())
            .map(|(r, _)| r.clone())
            .collect();
    }
    let (start, end) = match rows[..at].iter().rposition(|(_, d)| *d < depth) {
        Some(parent) => {
            let p_depth = rows[parent].1;
            let rest = &rows[parent + 1..];
            let len = rest.iter().position(|(_, d)| *d <= p_depth).unwrap_or(rest.len());
            (parent + 1, parent + 1 + len)
        }
        None => (0, rows.len()),
    };
    rows[start..end]
        .iter()
        .filter(|(r, d)| *d == depth && crate::shared_store::top_of_row(r).is_none())
        .map(|(r, _)| r.clone())
        .collect()
}

impl Workspace {
    fn tree_at(&self, rows: &[(String, usize)]) -> Option<usize> {
        let pick = |id: Option<String>| id.and_then(|id| rows.iter().position(|r| r.0 == id));
        pick(self.tree_cursor.clone())
            .or_else(|| pick(self.current.as_deref().map(|c| self.row_of(c))))
            .or_else(|| pick(self.folder_current.clone()))
    }

    pub(crate) fn select_sidebar_all(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.focus.is_focused(window)
            || !self.sidebar_open
            || self.focus_mode.on()
            || matches!(self.view, crate::app::View::Settings | crate::app::View::Trash)
            || self.layer_open(window)
            || self.rename.is_some()
            || self.row_menu.is_some()
            || self.create_menu.is_some()
            || self.doc_menu
            || self.mode_menu
            || self.history.is_some()
        {
            return false;
        }
        let rows = self.tree_rows();
        let at = self.tree_at(&rows)
            .or_else(|| self.batch.as_ref().and_then(|b| rows.iter().position(|(id, _)| b.contains(id))));
        let Some(at) = at else { return false };
        let ids: Vec<String> = sibling_scope(&rows, at)
            .into_iter()
            .filter(|id| self.in_batch_scope(id))
            .take(crate::sidebar::BATCH_LIMIT)
            .collect();
        if ids.is_empty() { return false }
        if self.batch.is_none() { self.batch_top = None; }
        self.batch = Some(ids);
        cx.notify();
        true
    }

    pub(crate) fn enter_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let rows = self.tree_rows();
        let Some(i) = self.tree_at(&rows).or((!rows.is_empty()).then_some(0)) else { return false };
        self.tree_cursor = Some(rows[i].0.clone());
        self.tree_reveal(i);
        window.focus(&self.focus, cx);
        crate::design::focus::show(window);
        cx.notify();
        true
    }

    pub(crate) fn tree_key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.sidebar_open || self.focus_mode.on() || self.rename.is_some() || self.row_menu.is_some() || self.create_menu.is_some() { return false }
        let m = &k.modifiers;
        let menu = (k.key == "f10" && m.shift && !m.platform && !m.control && !m.alt) || k.key == "menu";
        if !menu && (m.modified() && !(m.shift && k.key == "f10")) { return false }
        let rows = self.tree_rows();
        let at = self.tree_at(&rows);
        let id_at = |i: usize| rows[i].0.clone();
        match k.key.as_str() {
            "enter" | "space" | "f2" if at.is_some() => {
                let id = id_at(at.unwrap());
                match k.key.as_str() {
                    "f2" => self.start_rename(&id, window, cx),
                    "space" => { self.sidebar_click(&id, window, cx); window.focus(&self.focus, cx); }
                    _ => self.sidebar_click(&id, window, cx),
                }
                cx.notify();
                return true;
            }
            _ if menu => {
                let Some(i) = at else { return false };
                let Some(b) = self.tree_row_box(i) else { return false };
                let pos = point(b.left() + px(24.), b.bottom());
                self.row_menu = Some(RowMenu { id: id_at(i), pos, corner: Anchor::TopLeft, sub: false, batch: false, from: None });
                cx.notify();
                return true;
            }
            _ => {}
        }
        let depths: Vec<usize> = rows.iter().map(|r| r.1).collect();
        let Some(step) = tree_step(&depths, at, &k.key, |i| self.tree_opens(&rows[i].0), |i| self.expanded.contains(&rows[i].0)) else { return false };
        match step {
            Ok(i) => { self.tree_cursor = Some(id_at(i)); self.tree_reveal(i); }
            Err(open) => {
                let id = id_at(at.unwrap());
                if open { crate::folder_page::release_visits(Some(&id)); self.expanded.insert(id.clone()); } else { self.expanded.remove(&id); }
                self.tree_cursor = Some(id);
            }
        }
        cx.notify();
        true
    }

    pub(crate) fn tree_ring(&self, window: &Window) -> Option<String> {
        (crate::design::focus::visible() && self.focus.is_focused(window)).then(|| self.tree_cursor.clone()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::{sibling_scope, tree_step};

    #[test]
    fn arrows_walk_the_tree() {
        let d = [0, 1, 1, 0];
        let opens = |i: usize| i == 0 || i == 2;
        let open = |i: usize| i == 0;
        assert_eq!(tree_step(&d, Some(0), "down", opens, open), Some(Ok(1)));
        assert_eq!(tree_step(&d, Some(3), "down", opens, open), Some(Ok(3)), "stays at the end");
        assert_eq!(tree_step(&d, Some(0), "right", opens, open), Some(Ok(1)), "an open folder: its first row");
        assert_eq!(tree_step(&d, Some(2), "right", opens, open), Some(Err(true)), "a shut one opens");
        assert_eq!(tree_step(&d, Some(0), "left", opens, open), Some(Err(false)), "an open one shuts");
        assert_eq!(tree_step(&d, Some(1), "left", opens, open), Some(Ok(0)), "inside: to the parent");
        assert_eq!(tree_step(&d, Some(3), "left", opens, open), Some(Ok(3)));
        assert_eq!(tree_step(&d, None, "escape", opens, open), None);
        assert_eq!(tree_step(&d, None, "down", opens, open), Some(Ok(0)));
        assert_eq!(tree_step(&d, None, "up", opens, open), Some(Ok(3)));
        assert_eq!(tree_step(&d, None, "down", opens, open), Some(Ok(0)));
        assert_eq!(tree_step(&d, None, "up", opens, open), Some(Ok(3)));
        assert_eq!(tree_step(&d, Some(1), "x", opens, open), None);
    }

    #[test]
    fn select_all_stays_in_focused_rows_parent_folder() {
        let rows: Vec<(String, usize)> = vec![
            ("folder-a".into(), 1),
            ("a-1".into(), 2),
            ("a-sub".into(), 2),
            ("a-sub-1".into(), 3),
            ("a-2".into(), 2),
            ("doc-b".into(), 1),
            ("folder-c".into(), 1),
            ("c-1".into(), 2),
        ];
        assert_eq!(sibling_scope(&rows, 1), vec!["a-1", "a-sub", "a-2"]);
        assert_eq!(sibling_scope(&rows, 4), vec!["a-1", "a-sub", "a-2"]);
        assert_eq!(sibling_scope(&rows, 3), vec!["a-sub-1"]);
        assert_eq!(sibling_scope(&rows, 5), vec!["folder-a", "doc-b", "folder-c"]);
        assert_eq!(sibling_scope(&rows, 0), vec!["folder-a", "doc-b", "folder-c"]);
        assert_eq!(sibling_scope(&rows, 7), vec!["c-1"]);
        assert!(sibling_scope(&rows, 99).is_empty());

        let with_top: Vec<(String, usize)> = vec![
            (crate::shared_store::top_row("s1"), 0),
            ("f1".into(), 1),
            ("f1-doc".into(), 2),
            ("d1".into(), 1),
            (crate::shared_store::top_row("s2"), 0),
            ("d2".into(), 1),
        ];
        assert_eq!(sibling_scope(&with_top, 0), vec!["f1", "d1"]);
        assert_eq!(sibling_scope(&with_top, 3), vec!["f1", "d1"]);
        assert_eq!(sibling_scope(&with_top, 2), vec!["f1-doc"]);
    }
}
