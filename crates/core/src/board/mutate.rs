use super::random::random_integer;
use super::types::Element;
use super::utils::get_size_from_points;
use std::cell::Cell;

thread_local! {
    static FIXED_TIME: Cell<Option<i64>> = const { Cell::new(None) };
}

pub fn fix_timestamp(t: Option<i64>) { FIXED_TIME.with(|c| c.set(t)) }

pub fn with_one_timestamp<R>(f: impl FnOnce() -> R) -> R {
    let prev = FIXED_TIME.with(|c| c.get());
    if prev.is_none() { let now = get_updated_timestamp(); FIXED_TIME.with(|c| c.set(Some(now))); }
    let r = f();
    FIXED_TIME.with(|c| c.set(prev));
    r
}

pub fn get_updated_timestamp() -> i64 {
    FIXED_TIME.with(|c| c.get()).unwrap_or_else(|| {
        web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    })
}

fn differs(a: &mut Element, b: &Element) -> bool {
    let saved = (a.version, a.version_nonce, a.updated);
    (a.version, a.version_nonce, a.updated) = (b.version, b.version_nonce, b.updated);
    let differ = *a != *b;
    (a.version, a.version_nonce, a.updated) = saved;
    differ
}

fn apply(el: &mut Element, before: &Element, f: impl FnOnce(&mut Element)) -> bool {
    f(el);
    debug_assert!(el.id == before.id && el.created == before.created, "id and created are not updatable");
    if let (Some(a), Some(b)) = (before.points(), el.points())
        && a != b && el.width == before.width && el.height == before.height && !el.is_elbow_arrow()
    {
        (el.width, el.height) = get_size_from_points(b);
    }
    if !differs(el, before) { return false; }
    if el.version == before.version { el.version = before.version + 1; }
    if el.version_nonce == before.version_nonce { el.version_nonce = random_integer(); }
    el.updated = get_updated_timestamp();
    true
}

pub fn mutate_element(el: &mut Element, f: impl FnOnce(&mut Element)) -> bool {
    let before = el.clone();
    apply(el, &before, f)
}

pub fn new_element_with(el: &Element, f: impl FnOnce(&mut Element), force: bool) -> Element {
    let mut next = el.clone();
    if !apply(&mut next, el, f) && force { bump_version(&mut next, None); }
    next
}

pub fn bump_version(el: &mut Element, version: Option<i64>) {
    el.version = version.unwrap_or(el.version) + 1;
    el.version_nonce = random_integer();
    el.updated = get_updated_timestamp();
}
