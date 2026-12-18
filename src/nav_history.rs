use crate::app::Workspace;
use gpui::*;

actions!(nav_history, [GoBack, GoForward, GoUp]);

const MAX: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir { Back, Forward }

const LAYERS: [&str; 7] = ["Dialog", "Menu", "Confirm", "CountdownDialog", "ReminderPopover", "ButtonPanel", "Lightbox"];

pub fn dir_for(button: MouseButton) -> Option<Dir> {
    match button {
        MouseButton::Navigate(NavigationDirection::Back) => Some(Dir::Back),
        MouseButton::Navigate(NavigationDirection::Forward) => Some(Dir::Forward),
        _ => None,
    }
}

#[derive(Default)]
pub struct NavHistory {
    back: Vec<String>,
    forward: Vec<String>,
    at: Option<String>,
    going: Option<(Dir, String)>,
}

impl NavHistory {
    pub fn visit(&mut self, id: &str) {
        match self.going.take().filter(|(_, to)| to == id) {
            Some((dir, _)) => {
                let (from, to) = match dir { Dir::Back => (&mut self.back, &mut self.forward), Dir::Forward => (&mut self.forward, &mut self.back) };
                while from.pop().is_some_and(|x| x != id) {}
                to.extend(self.at.take());
            }
            None if self.at.as_deref() == Some(id) => {}
            None => {
                self.back.extend(self.at.take());
                if self.back.len() > MAX { self.back.remove(0); }
                self.forward.clear();
            }
        }
        self.at = Some(id.to_string());
    }

    pub fn target(&mut self, dir: Dir, exists: impl Fn(&str) -> bool) -> Option<String> {
        let at = self.at.clone();
        let list = match dir { Dir::Back => &mut self.back, Dir::Forward => &mut self.forward };
        while list.last().is_some_and(|x| !exists(x) || Some(x) == at.as_ref()) { list.pop(); }
        let to = list.last().cloned()?;
        self.going = Some((dir, to.clone()));
        Some(to)
    }

    #[cfg(test)]
    pub fn can_go(&self, dir: Dir) -> bool {
        !match dir { Dir::Back => &self.back, Dir::Forward => &self.forward }.is_empty()
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-[", GoBack, None), KeyBinding::new("cmd-]", GoForward, None)]);
    if crate::shortcuts::mac() { cx.bind_keys([KeyBinding::new("cmd-up", GoUp, None)]); }
    else { cx.bind_keys([KeyBinding::new("alt-left", GoBack, None), KeyBinding::new("alt-right", GoForward, None), KeyBinding::new("alt-up", GoUp, None)]); }
}

pub fn menu() -> Menu {
    use crate::settings::tr;
    Menu {
        name: tr("前往", "Go").into(),
        items: vec![MenuItem::action(tr("后退", "Back"), GoBack), MenuItem::action(tr("前进", "Forward"), GoForward), MenuItem::action(tr("上层文件夹", "Enclosing Folder"), GoUp)],
        disabled: false,
    }
}

impl Workspace {
    pub(crate) fn layer_open(&self, window: &Window) -> bool {
        self.search_open || self.move_dlg.is_some() || self.confirm.is_some() || self.dialog_focus.is_open()
            || window.context_stack().iter().any(|c| LAYERS.iter().any(|l| c.contains(l)))
    }

    pub(crate) fn go(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        if self.layer_open(window) { return }
        self.go_now(dir, window, cx);
    }

    pub(crate) fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layer_open(window) { return }
        let at = match self.view {
            crate::app::View::Doc => self.current.clone(),
            crate::app::View::Folder => self.folder_current.clone(),
            _ => None,
        };
        let Some(up) = at.and_then(|id| self.ancestors(&id).last().map(|e| e.id.clone())) else { return };
        self.open_folder(&up, window, cx);
    }

    pub(crate) fn go_now(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        if self.layer_open(window) { return }
        let entries = &self.entries;
        let Some(id) = self.nav.target(dir, |id| entries.iter().any(|e| e.id == id && e.meta.folder.is_none())) else { return };
        self.open(&id, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{dir_for, Dir, NavHistory};

    fn all(_: &str) -> bool { true }

    #[test]
    fn back_and_forward_walk_the_visits() {
        let mut h = NavHistory::default();
        for id in ["a", "b", "c"] { h.visit(id); }
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("b"));
        h.visit("b");
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("a"));
        h.visit("a");
        assert!(!h.can_go(Dir::Back));
        assert_eq!(h.target(Dir::Back, all), None);
        assert_eq!(h.target(Dir::Forward, all).as_deref(), Some("b"));
        h.visit("b");
        assert_eq!(h.target(Dir::Forward, all).as_deref(), Some("c"));
        h.visit("c");
        assert!(!h.can_go(Dir::Forward));
        h.visit("c");
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("b"));
    }

    #[test]
    fn a_new_page_drops_what_was_ahead() {
        let mut h = NavHistory::default();
        for id in ["a", "b", "c"] { h.visit(id); }
        h.target(Dir::Back, all);
        h.visit("b");
        h.visit("d");
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("b"));
    }

    #[test]
    fn a_step_counts_only_once_open() {
        let mut h = NavHistory::default();
        for id in ["a", "b"] { h.visit(id); }
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("a"));
        h.visit("x");
        assert!(!h.can_go(Dir::Forward));
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("b"));
        h.visit("b");
        assert_eq!(h.target(Dir::Back, all).as_deref(), Some("a"));
    }

    #[test]
    fn documents_gone_are_skipped() {
        let mut h = NavHistory::default();
        for id in ["a", "b", "a", "c"] { h.visit(id); }
        let live = |id: &str| id != "b";
        assert_eq!(h.target(Dir::Back, live).as_deref(), Some("a"));
        h.visit("a");
        assert_eq!(h.target(Dir::Back, live), None);
        assert!(!h.can_go(Dir::Back));
        assert_eq!(h.target(Dir::Forward, live).as_deref(), Some("c"));
    }

    #[test]
    fn history_is_bounded() {
        let mut h = NavHistory::default();
        for i in 0..250 { h.visit(&i.to_string()); }
        let mut n = 0;
        while let Some(id) = h.target(Dir::Back, all) { h.visit(&id); n += 1; }
        assert_eq!(n, super::MAX);
    }

    #[test]
    fn side_buttons_mean_back_and_forward() {
        use gpui::{MouseButton, NavigationDirection};
        assert_eq!(dir_for(MouseButton::Navigate(NavigationDirection::Back)), Some(Dir::Back));
        assert_eq!(dir_for(MouseButton::Navigate(NavigationDirection::Forward)), Some(Dir::Forward));
        for b in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] { assert_eq!(dir_for(b), None); }
    }
}
