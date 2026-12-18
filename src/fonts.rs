use gpui::App;
use std::sync::{Arc, RwLock};

static FAMILIES: RwLock<Option<Arc<Vec<String>>>> = RwLock::new(None);

pub fn families(cx: &App) -> Arc<Vec<String>> {
    if let Some(list) = FAMILIES.read().unwrap().as_ref() { return list.clone() }
    let list = Arc::new(tidy(cx.text_system().all_font_names()));
    *FAMILIES.write().unwrap() = Some(list.clone());
    list
}

fn tidy(mut list: Vec<String>) -> Vec<String> {
    list.retain(|name| !name.trim().is_empty() && !name.starts_with('.'));
    list.sort_by_cached_key(|f| f.to_lowercase());
    list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    list
}

pub fn added(family: &str) {
    if let Some(list) = FAMILIES.write().unwrap().as_mut() && !list.iter().any(|f| f.eq_ignore_ascii_case(family)) {
        let mut l = (**list).clone();
        l.push(family.to_string());
        *list = Arc::new(tidy(l));
    }
    OWN_GLYPHS.write().unwrap().retain(|(f, _)| !f.eq_ignore_ascii_case(family));
}

pub fn installed(family: &str, cx: &App) -> bool {
    families(cx).iter().any(|f| f.eq_ignore_ascii_case(family)) || other_name(family, cx)
}

fn missing(family: &str) -> bool {
    FAMILIES.read().unwrap().as_ref().is_some_and(|l| !l.iter().any(|f| f.eq_ignore_ascii_case(family)))
        && !OTHER_NAMES.read().unwrap().iter().any(|f| f.eq_ignore_ascii_case(family))
}

static OTHER_NAMES: RwLock<Vec<String>> = RwLock::new(Vec::new());

fn other_name(family: &str, cx: &App) -> bool {
    if !cfg!(target_os = "windows") || family.trim().is_empty() { return false }
    if OTHER_NAMES.read().unwrap().iter().any(|f| f.eq_ignore_ascii_case(family)) { return true }
    if families(cx).iter().any(|f| f.eq_ignore_ascii_case(family)) || !resolves(family, cx) { return false }
    OTHER_NAMES.write().unwrap().push(family.to_string());
    true
}

pub(crate) const NO_SUCH_FAMILY: &str = "Oh My Notes: no such family";

fn resolves(family: &str, cx: &App) -> bool {
    let ts = cx.text_system();
    ts.resolve_font(&gpui::font(family.to_string())) != ts.resolve_font(&gpui::font(NO_SUCH_FAMILY))
}

static CJK_PUNCT_MISSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn check_cjk_punct(cx: &App) {
    use std::sync::atomic::Ordering;
    static CHECKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if cfg!(target_os = "macos") || CHECKED.swap(true, Ordering::Relaxed) { return }
    CJK_PUNCT_MISSING.store(!resolves(crate::editor_ui::CJK_PUNCT_FONT, cx), Ordering::Relaxed);
}

pub fn cjk_punct_installed() -> bool { !CJK_PUNCT_MISSING.load(std::sync::atomic::Ordering::Relaxed) }

pub fn store(slot: &RwLock<Option<&'static str>>, family: &str) {
    let family = family.trim();
    let family = if missing(family) { "" } else { family };
    let mut cur = slot.write().unwrap();
    let same = match *cur { Some(f) => f == family, None => family.is_empty() };
    if same { return }
    *cur = if family.is_empty() { None } else { Some(&*Box::leak(family.to_string().into_boxed_str())) };
}

static OWN_GLYPHS: RwLock<Vec<(String, Glyphs)>> = RwLock::new(Vec::new());

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Glyphs { pub cjk_punct: bool, pub quotes: bool }

pub fn probe(family: &str, cx: &App) {
    let family = family.trim();
    if family.is_empty() || OWN_GLYPHS.read().unwrap().iter().any(|(f, _)| f == family) { return }
    other_name(family, cx);
    if crate::font_downloads::by_family(family).is_some_and(|e| !crate::font_downloads::registered(&e.id) && !installed(family, cx)) { return }
    let ts = cx.text_system();
    let id = ts.resolve_font(&gpui::font(family.to_string()));
    let width = |ch| ts.advance(id, gpui::px(16.), ch).ok().map(|s| s.width);
    let has = |ch| width(ch).is_some();
    let narrow = |ch| width(ch).is_some_and(|w| w < gpui::px(16. * 0.7));
    let g = if missing(family) { Glyphs::default() } else { Glyphs { cjk_punct: has('，') && has('（'), quotes: narrow('“') && narrow('’') } };
    OWN_GLYPHS.write().unwrap().push((family.to_string(), g));
}

pub fn own_glyphs(family: &str) -> Glyphs {
    OWN_GLYPHS.read().unwrap().iter().find(|(f, _)| f == family).map(|(_, g)| *g).unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn set_families_for_test(list: Option<Vec<String>>) {
    *FAMILIES.write().unwrap() = list.map(|l| Arc::new(tidy(l)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_sorts_dedups_and_drops_private_faces() {
        let l = tidy(["b", ".SystemUIFont", "A", "", "a", "C", "B"].map(String::from).to_vec());
        assert_eq!(l, ["A", "b", "C"]);
    }

    #[test]
    fn store_falls_back_when_uninstalled() {
        static SLOT: RwLock<Option<&'static str>> = RwLock::new(None);
        set_families_for_test(None);
        store(&SLOT, "Gone Sans");
        assert_eq!(*SLOT.read().unwrap(), Some("Gone Sans"));
        set_families_for_test(Some(vec!["Georgia".into(), "LXGW WenKai".into()]));
        store(&SLOT, "Gone Sans");
        assert_eq!(*SLOT.read().unwrap(), None);
        store(&SLOT, " LXGW WenKai ");
        assert_eq!(*SLOT.read().unwrap(), Some("LXGW WenKai"));
        store(&SLOT, "");
        assert_eq!(*SLOT.read().unwrap(), None);
        set_families_for_test(None);
    }

    #[test]
    fn unprobed_families_keep_the_swaps() {
        assert_eq!(own_glyphs(".SystemUIFont"), Glyphs::default());
    }
}
