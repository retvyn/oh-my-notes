use gpui::*;
use gpui::prelude::FluentBuilder;
use std::collections::BTreeMap;
use crate::{app::Workspace, settings::tr, theme::Theme};

actions!(workspace, [SwitchSpace1, SwitchSpace2, SwitchSpace3, SwitchSpace4, SwitchSpace5, SwitchSpace6, SwitchSpace7, SwitchSpace8, SwitchSpace9]);

pub fn bind_space_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-cmd-1", SwitchSpace1, None),
        KeyBinding::new("ctrl-cmd-2", SwitchSpace2, None),
        KeyBinding::new("ctrl-cmd-3", SwitchSpace3, None),
        KeyBinding::new("ctrl-cmd-4", SwitchSpace4, None),
        KeyBinding::new("ctrl-cmd-5", SwitchSpace5, None),
        KeyBinding::new("ctrl-cmd-6", SwitchSpace6, None),
        KeyBinding::new("ctrl-cmd-7", SwitchSpace7, None),
        KeyBinding::new("ctrl-cmd-8", SwitchSpace8, None),
        KeyBinding::new("ctrl-cmd-9", SwitchSpace9, None),
    ]);
}

pub struct Shortcuts { base: Vec<KeyBinding>, custom: BTreeMap<String, String> }
impl Global for Shortcuts {}
fn path() -> std::path::PathBuf { crate::store::Store::settings_dir().join("shortcuts.json") }
pub const GLOBAL_DEFAULT: &str = "alt-space";
pub fn global_key() -> String { saved("global").unwrap_or_else(|| GLOBAL_DEFAULT.into()) }
pub const LAST_ID: &str = "global-last";
pub const LAST_DEFAULT: &str = "cmd-alt-space";
pub fn last_key() -> String { saved(LAST_ID).unwrap_or_else(|| LAST_DEFAULT.into()) }
pub const TOGGLE_ID: &str = "global-toggle";
pub const TOGGLE_DEFAULT: &str = "";
pub fn toggle_key() -> String { saved(TOGGLE_ID).unwrap_or_else(|| TOGGLE_DEFAULT.into()) }
fn saved(id: &str) -> Option<String> {
    fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice::<BTreeMap<String,String>>(&b).ok()).and_then(|m| m.get(id).cloned())
}
fn is_global(id: &str) -> bool { id == "global" || id == LAST_ID || id == TOGGLE_ID }
pub const HOST_OS: OperatingSystem = if cfg!(target_os = "macos") { OperatingSystem::Mac } else { OperatingSystem::Windows };
pub fn parse_key(stroke: &str) -> Result<Keystroke, InvalidKeystrokeError> { Keystroke::parse_with_os(stroke, HOST_OS) }
fn unparse(k: &impl AsKeystroke) -> String { k.as_keystroke().unparse(HOST_OS) }
pub fn mac() -> bool { cfg!(target_os = "macos") }

pub fn secondary(m: &gpui::Modifiers) -> bool { if mac() { m.platform } else { m.control } }

pub fn init(cx: &mut App) {
    #[cfg(not(target_os = "macos"))]
    let again = cx.has_global::<Shortcuts>();
    let base = match cx.try_global::<Shortcuts>() { Some(s) => s.base.clone(), None => cx.key_bindings().borrow().bindings().cloned().collect::<Vec<_>>() };
    #[cfg(not(target_os = "macos"))]
    let base = if mac() || again { base } else { base.into_iter().filter_map(pc_binding).collect() };
    let mut custom = fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut p = crate::settings::prefs();
    if migrate_quick_switch(&mut custom, p.quick_hotkey) && write(&custom).is_ok() { p.quick_hotkey = true; let _ = crate::settings::save(&p); }
    let custom = yield_to_custom(&base, custom);
    cx.set_global(Shortcuts { base, custom });
    rebuild(cx);
}

fn yield_to_custom(base: &[KeyBinding], mut custom: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let taken: Vec<(String, Vec<Keystroke>)> = custom.iter().filter(|(_, k)| !k.is_empty()).filter_map(|(id, k)| Some((id.clone(), sequence(k).ok()?))).collect();
    for b in base {
        let name = b.action().name();
        if label(name).is_none() || custom.contains_key(name) { continue; }
        let keys = b.keystrokes().iter().map(AsKeystroke::as_keystroke).cloned().collect::<Vec<_>>();
        if taken.iter().any(|(id, k)| id != name && overlaps(&keys, k)) { custom.insert(name.into(), String::new()); }
    }
    custom
}

#[cfg(any(test, not(target_os = "macos")))]
fn pc_binding(binding: KeyBinding) -> Option<KeyBinding> {
    if !binding.action().name().contains("::ApplyColorPreset") && binding.predicate().is_some_and(|p| p.to_string().contains("EditorVim")) && !binding.keystrokes().iter().any(|k| k.modifiers().platform) { return Some(binding) }
    let keys = binding.keystrokes().iter().map(|k| unparse(k).replace("win-", "cmd-").replace("super-", "cmd-")).collect::<Vec<_>>().join(" ");
    if matches!(keys.as_str(), "ctrl-a" | "ctrl-b" | "ctrl-d" | "ctrl-e" | "ctrl-f" | "ctrl-h" | "ctrl-n" | "ctrl-p" | "ctrl-backspace") { return None; }
    if keys == "cmd-backspace" { return None; }
    if binding.action().name().contains("nav_history::") && matches!(keys.as_str(), "alt-left" | "alt-right" | "alt-up") { return load(&keys, &binding); }
    if binding.action().name().starts_with("board::") { return load(&keys.replace("cmd-", "ctrl-"), &binding); }
    if binding.action().name().contains("::ApplyColorPreset") && keys.starts_with("ctrl-alt-") { return load(&keys.replacen("ctrl-alt-", "alt-shift-", 1), &binding); }
    if let Some(n) = binding.action().name().strip_prefix("workspace::SwitchSpace") { return load(&format!("alt-{n}"), &binding); }
    let keys = if binding.action().name().ends_with("::InlineCode") { "ctrl-shift-c".to_string() } else if binding.action().name().ends_with("::CopyMarkdown") { "ctrl-shift-m".to_string() }
        else if binding.action().name().ends_with("::CopyPath") { "shift-alt-c".to_string() } else if binding.action().name().ends_with("::CopyRelativePath") { "shift-alt-r".to_string() } else if binding.action().name().ends_with("::ToggleOutline") { "alt-shift-o".to_string() } else { keys.split(' ').map(|key| match key {
        "cmd-left" => "home".into(), "cmd-right" => "end".into(),
        "cmd-shift-left" => "shift-home".into(), "cmd-shift-right" => "shift-end".into(),
        "cmd-up" => "ctrl-home".into(), "cmd-down" => "ctrl-end".into(),
        "cmd-shift-up" => "ctrl-shift-home".into(), "cmd-shift-down" => "ctrl-shift-end".into(),
        "alt-left" | "alt-right" | "alt-shift-left" | "alt-shift-right" | "alt-backspace" | "alt-delete" => key.replacen("alt-", "ctrl-", 1),
        _ => key.replace("cmd-", "ctrl-"),
    }).collect::<Vec<String>>().join(" ") };
    load(&keys, &binding)
}

fn load(keys: &str, like: &KeyBinding) -> Option<KeyBinding> {
    KeyBinding::load_unmapped(keys, like.action().boxed_clone(), like.predicate(), like.action_input(), HOST_OS).ok()
}

#[cfg(test)]
mod tests {
    use super::{migrate_quick_switch, pc_binding, store, stored, unparse};
    use std::collections::BTreeMap;
    #[test]
    fn show_hide_app_has_no_key_until_set() {
        use super::{is_global, TOGGLE_DEFAULT, TOGGLE_ID};
        assert!(is_global(TOGGLE_ID) && TOGGLE_DEFAULT.is_empty());
        let mut custom = BTreeMap::new();
        assert_eq!(stored(&custom, TOGGLE_ID, TOGGLE_DEFAULT), "");
        store(&mut custom, TOGGLE_ID, "ctrl-alt-q", TOGGLE_DEFAULT);
        assert_eq!(stored(&custom, TOGGLE_ID, TOGGLE_DEFAULT), "ctrl-alt-q");
        store(&mut custom, TOGGLE_ID, "", TOGGLE_DEFAULT);
        assert!(custom.is_empty());
    }
    #[test]
    fn a_cleared_key_is_off_until_reset() {
        let mut custom = BTreeMap::new();
        assert_eq!(stored(&custom, "global", "alt-space"), "alt-space");
        store(&mut custom, "global", "", "alt-space");
        assert_eq!(stored(&custom, "global", "alt-space"), "");
        store(&mut custom, "global", "alt-space", "alt-space");
        assert!(custom.is_empty());
        assert_eq!(stored(&custom, "global", "alt-space"), "alt-space");
        store(&mut custom, "global-last", "", "cmd-alt-space");
        assert_eq!((stored(&custom, "global", "alt-space"), stored(&custom, "global-last", "cmd-alt-space")), ("alt-space".into(), String::new()));
    }
    #[test]
    fn the_old_quick_note_switch_off_clears_its_key() {
        let mut custom = BTreeMap::from([("global".to_string(), "ctrl-alt-n".to_string())]);
        assert!(!migrate_quick_switch(&mut custom, true));
        assert_eq!(custom["global"], "ctrl-alt-n");
        assert!(migrate_quick_switch(&mut custom, false));
        assert_eq!(custom["global"], "");
        assert!(!migrate_quick_switch(&mut custom, false));
        let mut fresh = BTreeMap::new();
        assert!(migrate_quick_switch(&mut fresh, false));
        assert_eq!(stored(&fresh, "global", "alt-space"), "");
    }
    use gpui::KeyBinding;
    #[test]
    fn pc_word_deletion_has_no_line_deletion_collision() {
        use crate::editor::keymap::{DeleteWordBack, DeleteWordForward, DeleteToLineStart, Backspace};
        for (binding, expected) in [
            (KeyBinding::new("alt-backspace", DeleteWordBack, Some("Editor")), "ctrl-backspace"),
            (KeyBinding::new("alt-delete", DeleteWordForward, Some("Editor")), "ctrl-delete"),
        ] {
            let mapped = pc_binding(binding).unwrap();
            assert_eq!(unparse(&mapped.keystrokes()[0]), expected);
        }
        assert!(pc_binding(KeyBinding::new("cmd-backspace", DeleteToLineStart, Some("Editor"))).is_none());
        assert!(pc_binding(KeyBinding::new("ctrl-backspace", Backspace, Some("Editor"))).is_none());
    }
    #[test]
    fn board_keys_on_pc_are_excalidraws() {
        use crate::board::keys::{AlignTop, FlowLeft, NavLeft, SelectAll, Undo};
        for (binding, expected) in [
            (KeyBinding::new("cmd-left", FlowLeft, Some("Board")), "ctrl-left"),
            (KeyBinding::new("alt-left", NavLeft, Some("Board")), "alt-left"),
            (KeyBinding::new("cmd-shift-up", AlignTop, Some("Board")), "ctrl-shift-up"),
            (KeyBinding::new("cmd-a", SelectAll, Some("Board")), "ctrl-a"),
            (KeyBinding::new("cmd-z", Undo, Some("Board")), "ctrl-z"),
        ] {
            assert_eq!(unparse(&pc_binding(binding).unwrap().keystrokes()[0]), expected);
        }
    }
    #[test]
    fn copy_and_inline_code_keep_distinct_pc_shortcuts() {
        use crate::editor::keymap::{Copy, InlineCode};
        let copy = pc_binding(KeyBinding::new("cmd-c", Copy, Some("Editor"))).unwrap();
        let code = pc_binding(KeyBinding::new("cmd-ctrl-c", InlineCode, Some("Editor"))).unwrap();
        assert_eq!(copy.keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["ctrl-c"]);
        assert_eq!(code.keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["ctrl-shift-c"]);
        assert_ne!(copy.keystrokes(), code.keystrokes());
        let md = pc_binding(KeyBinding::new("cmd-shift-c", crate::editor::keymap::CopyMarkdown, Some("Editor"))).unwrap();
        assert_eq!(md.keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["ctrl-shift-m"]);
    }
    #[test]
    fn copy_path_keys() {
        use crate::copy_path::{CopyPath, CopyRelativePath, KEYS};
        let keys = |b: KeyBinding| pc_binding(b).unwrap().keystrokes().iter().map(|k| { let m = k.modifiers(); (m.control, m.alt, m.shift, m.platform, k.key().to_string()) }).collect::<Vec<_>>();
        assert_eq!(keys(KeyBinding::new(KEYS[0], CopyPath, None)), [(false, true, true, false, "c".to_string())]);
        assert_eq!(keys(KeyBinding::new(KEYS[1], CopyRelativePath, None)), [(false, true, true, false, "r".to_string())]);
        assert!(!["cmd-alt-c", "cmd-shift-c", "cmd-ctrl-c"].contains(&KEYS[0]));
    }
    #[test]
    fn vim_toggle_is_shift_j_on_every_platform() {
        let vim = KeyBinding::new("cmd-shift-j", crate::editor::vim::ToggleVim, None);
        assert_eq!(pc_binding(vim).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["ctrl-shift-j"]);
        let md = pc_binding(KeyBinding::new("cmd-shift-c", crate::editor::keymap::CopyMarkdown, Some("Editor"))).unwrap();
        assert_eq!(md.keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["ctrl-shift-m"]);
        assert_eq!(super::keys("⌘ + Shift + J"), if cfg!(target_os = "macos") { "⌘ + Shift + J" } else { "Ctrl + Shift + J" });
        assert_eq!(super::info("workspace::ToggleVim").map(|i| i.0), Some(2));
    }
    #[test]
    fn toggle_outline_shortcut_maps_cleanly_on_pc() {
        let binding = KeyBinding::new("cmd-alt-o", crate::modes::ToggleOutline, None);
        let mapped = pc_binding(binding).unwrap();
        assert_eq!(mapped.keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["alt-shift-o"]);
        assert_eq!(super::info("workspace::ToggleOutline").map(|i| i.0), Some(1));
    }
    #[test]
    fn pc_back_and_forward_are_alt_arrows() {
        use crate::nav_history::{GoBack, GoForward};
        let keys = |b: KeyBinding| pc_binding(b).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>();
        assert_eq!(keys(KeyBinding::new("cmd-[", GoBack, None)), ["ctrl-["]);
        assert_eq!(keys(KeyBinding::new("cmd-]", GoForward, None)), ["ctrl-]"]);
        assert_eq!(keys(KeyBinding::new("alt-left", GoBack, None)), ["alt-left"]);
        assert_eq!(keys(KeyBinding::new("alt-right", GoForward, None)), ["alt-right"]);
        assert_eq!(keys(KeyBinding::new("alt-up", crate::nav_history::GoUp, None)), ["alt-up"]);
        assert_eq!(keys(KeyBinding::new("cmd-alt-b", crate::app::ToggleSidebar, None)), ["ctrl-alt-b"]);
        for words in [KeyBinding::new("alt-left", crate::editor::keymap::WordLeft, Some("Editor")), KeyBinding::new("alt-right", crate::input::WordRight, Some("TextField"))] {
            assert_ne!(pc_binding(words).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>(), ["alt-left"]);
        }
    }
    #[test]
    fn vim_ctrl_keys_stay_as_written_on_pcs() {
        use crate::editor::keymap::{Escape, Undo, VimCtrlD, VimCtrlO};
        let v = Some("EditorVim");
        let keys = |b: KeyBinding| pc_binding(b).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>();
        assert_eq!(keys(KeyBinding::new("ctrl-d", VimCtrlD, v)), ["ctrl-d"]);
        assert_eq!(keys(KeyBinding::new("ctrl-o", VimCtrlO, v)), ["ctrl-o"]);
        assert_eq!(keys(KeyBinding::new("ctrl-[", Escape, v)), ["ctrl-["]);
        assert_eq!(keys(KeyBinding::new("cmd-z", Undo, v)), ["ctrl-z"]);
        use crate::editor::keymap::{ApplyColorPreset1, Bold, InlineCode};
        for v in [v, Some("Editor")] {
            assert_eq!(keys(KeyBinding::new("cmd-b", Bold, v)), ["ctrl-b"]);
            assert_eq!(keys(KeyBinding::new("cmd-ctrl-c", InlineCode, v)), ["ctrl-shift-c"]);
            assert_eq!(keys(KeyBinding::new("ctrl-alt-1", ApplyColorPreset1, v)), ["alt-shift-1"]);
        }
        assert!(pc_binding(KeyBinding::new("ctrl-d", crate::editor::keymap::Delete, Some("Editor"))).is_none());
    }
    #[test]
    fn new_defaults_keep_custom_keys() {
        use super::{Shortcuts, yield_to_custom, default_key};
        use crate::{app::{ToggleSidebar, FocusSearch}, nav_history::{GoBack, GoForward}};
        let base = vec![KeyBinding::new("cmd-alt-b", ToggleSidebar, None), KeyBinding::new("cmd-\\", ToggleSidebar, None), KeyBinding::new("cmd-[", GoBack, None), KeyBinding::new("cmd-]", GoForward, None), KeyBinding::new("cmd-j", FocusSearch, None)];
        let custom = |pairs: &[(&str, &str)]| pairs.iter().map(|(a, k)| (a.to_string(), k.to_string())).collect::<std::collections::BTreeMap<_, _>>();
        let mine = custom(&[("workspace::ToggleSidebar", "cmd-shift-s"), ("workspace::FocusSearch", "")]);
        let s = Shortcuts { custom: yield_to_custom(&base, mine.clone()), base: base.clone() };
        assert_eq!(s.custom, mine);
        let host = |mac_key: &str| if cfg!(target_os = "macos") { mac_key.to_string() } else if cfg!(target_os = "windows") { mac_key.replace("cmd", "win") } else { mac_key.replace("cmd", "super") };
        assert_eq!(default_key(&s, "workspace::ToggleSidebar"), host("alt-cmd-b"));
        assert_eq!(default_key(&s, "nav_history::GoBack"), host("cmd-["));
        let mine = custom(&[("workspace::FocusSearch", "cmd-[")]);
        let s = Shortcuts { custom: yield_to_custom(&base, mine), base };
        assert_eq!(s.custom, custom(&[("workspace::FocusSearch", "cmd-["), ("nav_history::GoBack", "")]));
    }
    #[test]
    fn json_shortcuts_stay_clear_of_add_comment_and_altgr() {
        use crate::editor::keymap::{AddComment, CompactJson, FormatJson};
        let keys = |b: KeyBinding| pc_binding(b).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>();
        let fmt = keys(KeyBinding::new("alt-shift-m", FormatJson, Some("Editor")));
        let cmp = keys(KeyBinding::new("alt-shift-n", CompactJson, Some("Editor")));
        let comment = keys(KeyBinding::new("cmd-alt-m", AddComment, Some("Editor")));
        assert_eq!(fmt, ["alt-shift-m"]);
        assert_eq!(cmp, ["alt-shift-n"]);
        assert_ne!(fmt, comment);
        assert_ne!(cmp, comment);
    }
    #[test]
    fn space_shortcuts_stay_clear_of_tabs_headings_and_color_presets() {
        use super::{SwitchSpace1, SwitchSpace9};
        use crate::editor::keymap::{ApplyColorPreset1, TurnH1};
        use crate::tabs::{SelectLastTab, SelectTab1};
        let keys = |b: KeyBinding| pc_binding(b).unwrap().keystrokes().iter().map(unparse).collect::<Vec<_>>();
        let s1 = keys(KeyBinding::new("ctrl-cmd-1", SwitchSpace1, None));
        let s9 = keys(KeyBinding::new("ctrl-cmd-9", SwitchSpace9, None));
        let tab1 = keys(KeyBinding::new("cmd-1", SelectTab1, None));
        let tab9 = keys(KeyBinding::new("cmd-9", SelectLastTab, None));
        let h1 = keys(KeyBinding::new("cmd-alt-1", TurnH1, Some("Editor")));
        let preset1 = keys(KeyBinding::new("ctrl-alt-1", ApplyColorPreset1, Some("Editor")));
        assert_eq!(s1, ["alt-1"]);
        assert_eq!(s9, ["alt-9"]);
        assert_ne!(s1, tab1);
        assert_ne!(s9, tab9);
        assert_ne!(s1, h1);
        assert_ne!(s1, preset1);
        assert_eq!(super::info("workspace::SwitchSpace1").map(|i| i.0), Some(0));
    }
}
pub fn windows_keys(s: &str) -> String {
    const SYMBOLS: [(&str, usize); 4] = [("⌘", 0), ("⌃", 1), ("⌥", 2), ("⇧", 3)];
    let modifier = |t: &str, first: bool| -> Option<(usize, usize)> {
        SYMBOLS.iter().find(|(m, _)| t.starts_with(m)).map(|(m, i)| (*i, m.len()))
            .or_else(|| if first { None } else { [("Control", 1), ("Shift", 3)].iter().find(|(w, _)| t.starts_with(w) && !t[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())).map(|(w, i)| (*i, w.len())) })
    };
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let Some(_) = modifier(&s[i..], true) else {
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        };
        let (start, mut j, mut held, mut spaced) = (i, i, [false; 4], false);
        while let Some((m, n)) = modifier(&s[j..], j == start) {
            held[m] = true;
            j += n;
            let rest = &s[j..];
            let gap = rest.len() - rest.trim_start_matches(' ').len();
            if rest[gap..].starts_with("+ ") { spaced = true; j += gap + 1; j += s[j..].len() - s[j..].trim_start_matches(' ').len(); } else { j += gap; }
        }
        let rest = &s[j..];
        let key_len = if rest.starts_with('&') { rest.find(';').map_or(0, |e| e + 1) } else {
            rest.chars().next().filter(|c| !c.is_whitespace() && *c != '<').map_or(0, |c| c.len_utf8() + rest[c.len_utf8()..].chars().take_while(|c| c.is_ascii_alphanumeric()).map(char::len_utf8).sum::<usize>())
        };
        let mut key = rest[..key_len].to_string();
        let [cmd, mut ctrl, alt, mut shift] = held;
        if key.is_empty() || cmd && ctrl && !(key.eq_ignore_ascii_case("c") && !alt && !shift) {
            out.push_str(&s[start..j + key_len]);
            i = j + key_len;
            continue;
        }
        if cmd && ctrl { shift = true; }
        else if cmd { match key.as_str() {
            "←" => key = "Home".into(), "→" => key = "End".into(),
            "↑" => { key = "Home".into(); ctrl = true; } "↓" => { key = "End".into(); ctrl = true; }
            _ => ctrl = true,
        } }
        let parts: Vec<&str> = [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")].into_iter().filter(|(on, _)| *on).map(|(_, n)| n).chain(Some(key.as_str())).collect();
        out.push_str(&parts.join(if spaced { " + " } else { "+" }));
        i = j + key_len;
    }
    out
}

fn first_group_hint() -> &'static str {
    if cfg!(not(target_os = "macos")) { tr("第一组请包含 Ctrl 或 Alt", "Start with Ctrl or Alt") } else { tr("第一组请包含 ⌘、⌃ 或 ⌥", "Start with ⌘, ⌃ or ⌥") }
}

pub fn keys(s: &'static str) -> &'static str {
    if mac() { return s }
    static CACHE: std::sync::Mutex<BTreeMap<&'static str, &'static str>> = std::sync::Mutex::new(BTreeMap::new());
    let mut cache = CACHE.lock().unwrap();
    cache.entry(s).or_insert_with(|| Box::leak(windows_keys(s).into_boxed_str()))
}

pub const NEW_DOC: &str = "cmd-n";

static CUSTOM: std::sync::RwLock<BTreeMap<String, String>> = std::sync::RwLock::new(BTreeMap::new());
static HINTS: std::sync::Mutex<BTreeMap<String, &'static str>> = std::sync::Mutex::new(BTreeMap::new());

pub fn hint(action: &str, default: &'static str) -> &'static str {
    let Some(key) = CUSTOM.read().unwrap().get(action).cloned() else { return keys(default) };
    let mut cache = HINTS.lock().unwrap();
    if let Some(h) = cache.get(&key) { return h }
    let text = key.split(' ').map(|stroke| {
        let Ok(k) = parse_key(stroke) else { return stroke.to_string() };
        let m = k.modifiers;
        let names = if !mac() { [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.platform, "Win")] } else { [(m.platform, "⌘"), (m.alt, "⌥"), (m.shift, "Shift"), (m.control, "Control")] };
        let mut parts: Vec<String> = names.into_iter().filter(|(on, _)| *on).map(|(_, s)| s.to_string()).collect();
        parts.push(match k.key.as_str() { "space" => "Space".into(), "enter" => "Enter".into(), k if k.chars().count() == 1 => k.to_uppercase(), k => { let mut c = k.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() } });
        parts.join(" + ")
    }).collect::<Vec<_>>().join(", ");
    let leaked: &'static str = Box::leak(text.into_boxed_str());
    cache.insert(key, leaked);
    leaked
}

pub fn rebuild(cx: &mut App) {
    *CUSTOM.write().unwrap() = cx.global::<Shortcuts>().custom.clone();
    let s = cx.global::<Shortcuts>();
    let bindings: Vec<_> = s.base.iter().filter(|b| !s.custom.get(b.action().name()).is_some_and(|key| key.is_empty())).map(|b| {
        s.custom.get(b.action().name()).and_then(|key| load(key, b)).unwrap_or_else(|| b.clone())
    }).collect();
    cx.clear_key_bindings(); cx.bind_keys(bindings);
}

const GROUPS: [(&str, &str); 5] = [("应用与窗口", "App & windows"), ("文档", "Documents"), ("编辑", "Editing"), ("文字样式", "Text styles"), ("段落与块", "Paragraphs & blocks")];

fn info(name: &str) -> Option<(usize, &'static str, &'static str)> {
    Some(match name.rsplit("::").next().unwrap_or(name) {
        "NewDoc" => (0, "新建文档", "New document"),
        "QuickNew" => (0, "新建笔记窗口", "New note window"),
        "CloseWindow" => (0, "关闭窗口", "Close window"),
        "NewTab" => (0, "新建标签页", "New tab"),
        "CloseTab" => (0, "关闭标签页", "Close tab"),
        "ReopenClosedTab" => (0, "重新打开关闭的标签页", "Reopen closed tab"),
        "NextTab" => (0, "显示下一个标签页", "Show next tab"),
        "PreviousTab" => (0, "显示上一个标签页", "Show previous tab"),
        "SelectTab1" => (0, "第 1 个标签页", "Tab 1"),
        "SelectTab2" => (0, "第 2 个标签页", "Tab 2"),
        "SelectTab3" => (0, "第 3 个标签页", "Tab 3"),
        "SelectTab4" => (0, "第 4 个标签页", "Tab 4"),
        "SelectTab5" => (0, "第 5 个标签页", "Tab 5"),
        "SelectTab6" => (0, "第 6 个标签页", "Tab 6"),
        "SelectTab7" => (0, "第 7 个标签页", "Tab 7"),
        "SelectTab8" => (0, "第 8 个标签页", "Tab 8"),
        "SelectLastTab" => (0, "最后一个标签页", "Last tab"),
        "SwitchSpace1" => (0, "第 1 个空间", "Space 1"),
        "SwitchSpace2" => (0, "第 2 个空间", "Space 2"),
        "SwitchSpace3" => (0, "第 3 个空间", "Space 3"),
        "SwitchSpace4" => (0, "第 4 个空间", "Space 4"),
        "SwitchSpace5" => (0, "第 5 个空间", "Space 5"),
        "SwitchSpace6" => (0, "第 6 个空间", "Space 6"),
        "SwitchSpace7" => (0, "第 7 个空间", "Space 7"),
        "SwitchSpace8" => (0, "第 8 个空间", "Space 8"),
        "SwitchSpace9" => (0, "第 9 个空间", "Space 9"),
        "HideApp" => (0, "隐藏 Oh My Notes", "Hide Oh My Notes"),
        "Minimize" => (0, "最小化窗口", "Minimize window"),
        "ToggleFullScreen" => (0, "进入 / 退出全屏", "Enter / exit full screen"),
        "OpenSettings" => (0, "打开设置", "Open Settings"),
        "ToggleSidebar" => (0, "展开 / 收起侧栏", "Show / hide sidebar"),
        "RevealInSidebar" => (0, "在侧栏中显示", "Reveal in sidebar"),
        "CopyPath" => (1, "复制路径", "Copy path"),
        "CopyRelativePath" => (1, "复制相对路径", "Copy relative path"),
        "ToggleFocus" => (1, "进入 / 退出专注模式", "Enter / exit Focus Mode"),
        "ToggleDarkMode" => (0, "切换深色 / 浅色", "Toggle dark mode"),
        "GoBack" => (0, "后退", "Back"),
        "GoForward" => (0, "前进", "Forward"),
        "GoUp" => (0, "上层文件夹", "Enclosing folder"),
        "FocusSearch" => (0, "搜索文档", "Search documents"),
        "ToggleShortcuts" => (0, "查看快捷键", "Show shortcuts"),
        "FocusNextPart" => (0, "焦点移到下一个区域", "Focus next part"),
        "FocusPrevPart" => (0, "焦点移到上一个区域", "Focus previous part"),
        "OpenFile" => (1, "打开 Markdown 文件", "Open Markdown file"),
        "OpenFolder" => (1, "添加空间", "Add space"),
        "ImportDoc" => (1, "导入文档", "Import documents"),
        "ClipWebPage" => (1, "剪藏网页", "Clip web page"),
        "Save" => (1, "保存文档", "Save document"),
        "EditMode" => (1, "编辑模式", "Edit mode"),
        "ReadMode" => (1, "阅读模式", "Reading mode"),
        "ToggleOutline" => (1, "展开 / 收起目录", "Show / hide outline"),
        "ToggleTypewriter" => (1, "打字机模式", "Typewriter mode"),
        "ZoomInText" => (1, "放大正文", "Zoom in"),
        "ZoomOutText" => (1, "缩小正文", "Zoom out"),
        "ResetTextZoom" => (1, "正文实际大小", "Actual size"),
        "ToggleParagraphFocus" => (1, "段落聚焦", "Paragraph focus"),
        "FindInDoc" => (1, "文档内查找", "Find in document"),
        "ReplaceInDoc" => (1, "查找和替换", "Find and replace"),
        "Undo" => (2, "撤销", "Undo"),
        "Redo" => (2, "重做", "Redo"),
        "Copy" => (2, "复制", "Copy"),
        "CopyMarkdown" => (2, "复制为 Markdown", "Copy as Markdown"),
        "ToggleVim" => (2, "Vim 编辑模式", "Vim mode"),
        "Cut" => (2, "剪切", "Cut"),
        "Paste" => (2, "粘贴", "Paste"),
        "SelectAll" => (2, "全选", "Select all"),
        "PastePlain" => (2, "粘贴为纯文本", "Paste as plain text"),
        "FormatJson" => (2, "格式化 JSON", "Format JSON"),
        "CompactJson" => (2, "压缩 JSON", "Compact JSON"),
        "Link" => (2, "插入链接", "Insert link"),
        "InsertReminder" => (2, "插入提醒", "Insert reminder"),
        "MoveBlockUp" => (2, "上移当前块", "Move block up"),
        "MoveBlockDown" => (2, "下移当前块", "Move block down"),
        "ToggleTodo" => (2, "切换任务完成状态", "Check / uncheck to-do"),
        "AddComment" => (2, "评论", "Comment"),
        "Bold" => (3, "加粗", "Bold"),
        "Italic" => (3, "斜体", "Italic"),
        "Underline" => (3, "下划线", "Underline"),
        "Strike" => (3, "删除线", "Strikethrough"),
        "InlineCode" => (3, "行内代码", "Inline code"),
        "ApplyLastColor" => (3, "应用上次的文字色和背景色", "Apply last colors"),
        "ApplyColorPreset1" => (3, "我的配色 1", "My colors 1"),
        "ApplyColorPreset2" => (3, "我的配色 2", "My colors 2"),
        "ApplyColorPreset3" => (3, "我的配色 3", "My colors 3"),
        "ApplyColorPreset4" => (3, "我的配色 4", "My colors 4"),
        "ApplyColorPreset5" => (3, "我的配色 5", "My colors 5"),
        "ApplyColorPreset6" => (3, "我的配色 6", "My colors 6"),
        "ApplyColorPreset7" => (3, "我的配色 7", "My colors 7"),
        "ApplyColorPreset8" => (3, "我的配色 8", "My colors 8"),
        "TurnText" => (4, "正文", "Text"),
        "TurnH1" => (4, "1 级标题", "Heading 1"),
        "TurnH2" => (4, "2 级标题", "Heading 2"),
        "TurnH3" => (4, "3 级标题", "Heading 3"),
        "TurnH4" => (4, "4 级标题", "Heading 4"),
        "TurnH5" => (4, "5 级标题", "Heading 5"),
        "TurnH6" => (4, "6 级标题", "Heading 6"),
        "TurnH7" => (4, "7 级标题", "Heading 7"),
        "TurnH8" => (4, "8 级标题", "Heading 8"),
        "TurnH9" => (4, "9 级标题", "Heading 9"),
        "TurnOrdered" => (4, "有序列表", "Numbered list"),
        "TurnBullet" => (4, "无序列表", "Bulleted list"),
        "TurnTodo" => (4, "任务列表", "To-do list"),
        "TurnCode" => (4, "代码块", "Code block"),
        "TurnQuote" => (4, "引用", "Quote"),
        "InsertDivider" => (4, "分隔线", "Divider"),
        "InsertTable" => (4, "插入表格", "Insert table"),
        "AlignLeft" => (4, "左对齐", "Align left"),
        "AlignCenter" => (4, "居中对齐", "Align center"),
        "AlignRight" => (4, "右对齐", "Align right"),
        "AlignJustify" => (4, "两端对齐", "Justify"),
        _ => return None,
    })
}
pub fn label(name: &str) -> Option<&'static str> { info(name).map(|(_, zh, en)| tr(zh, en)) }
fn store(custom: &mut BTreeMap<String, String>, id: &str, key: &str, default: &str) {
    if key == default { custom.remove(id); } else { custom.insert(id.into(), key.into()); }
}
fn stored(custom: &BTreeMap<String, String>, id: &str, default: &str) -> String { custom.get(id).cloned().unwrap_or_else(|| default.into()) }
fn migrate_quick_switch(custom: &mut BTreeMap<String, String>, quick_hotkey: bool) -> bool {
    if quick_hotkey || custom.get("global").is_some_and(String::is_empty) { return false }
    custom.insert("global".into(), String::new());
    true
}
fn default_key(s: &Shortcuts, id: &str) -> String {
    if id == "global" { return GLOBAL_DEFAULT.into(); }
    if id == LAST_ID { return LAST_DEFAULT.into(); }
    if id == TOGGLE_ID { return TOGGLE_DEFAULT.into(); }
    if id.ends_with("::NewDoc") { return if cfg!(not(target_os = "macos")) { "ctrl-n" } else { "cmd-n" }.into(); }
    s.base.iter().find(|b| b.action().name() == id).map(|b| b.keystrokes().iter().map(unparse).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}
pub fn key_of(cx: &App, id: &str) -> String {
    cx.try_global::<Shortcuts>().map(|s| stored(&s.custom, id, &default_key(s, id))).unwrap_or_default()
}
pub fn rows(cx: &App) -> Vec<(String, String, String)> {
    let Some(s) = cx.try_global::<Shortcuts>() else { return vec![] };
    let mut rows: Vec<(usize, String, String, String)> = vec![];
    let mine = |n: &str| n.starts_with("editor::") || n.starts_with("workspace::");
    let mut names: Vec<&str> = s.base.iter().map(|b| b.action().name()).collect();
    names.sort_by_key(|n| !mine(n));
    for name in names {
        if let Some(title) = label(name) {
            if rows.iter().any(|(_, id, t, _)| id == name || t == title) { continue; }
            rows.push((info(name).unwrap().0, name.into(), title.into(), key_of(cx, name)));
        }
    }
    rows.sort_by_key(|r| r.0);
    [("global".to_string(), tr("全局快速新建笔记窗口", "Quick note from anywhere").to_string(), global_key()), (LAST_ID.to_string(), tr("打开上次使用的文档", "Open last used document").to_string(), key_of(cx, LAST_ID)), (TOGGLE_ID.to_string(), tr("显示 / 隐藏 Oh My Notes", "Show / hide Oh My Notes").to_string(), key_of(cx, TOGGLE_ID))]
        .into_iter().filter(|_| cfg!(target_os = "macos"))
        .chain(rows.into_iter().map(|(_, id, t, k)| (id, t, k))).collect()
}
fn clear_button(id: SharedString) -> crate::design::Button {
    use crate::ui::TipExt;
    crate::design::Button::ghost(id).icon("bin").invisible().group_hover("shortcut-row", |s| s.visible()).tip(tr("移除", "Remove"), None)
}
pub fn pretty(key: &str) -> String {
    if key.is_empty() { return tr("未设置", "Not set").into(); }
    strokes(key).into_iter().map(|parts| parts.join(if mac() { " " } else { "+" })).collect::<Vec<_>>().join("  →  ")
}
pub fn strokes(key: &str) -> Vec<Vec<String>> {
    key.split(' ').filter(|s| !s.is_empty()).map(|stroke| {
        let Ok(ks) = parse_key(stroke) else { return vec![stroke.to_string()] };
        let m = ks.modifiers;
        let win = !mac();
        let names = if win { [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.platform, if cfg!(target_os = "windows") { "Win" } else { "Super" })] } else { [(m.control, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.platform, "⌘")] };
        let mut out: Vec<String> = names.into_iter().filter(|(on, _)| *on).map(|(_, s)| s.to_string()).collect();
        out.push(match ks.key.as_str() {
            "space" => "Space".into(), "escape" => "Esc".into(),
            "enter" | "backspace" | "delete" | "tab" if win => { let k = ks.key.as_str(); k[..1].to_uppercase() + &k[1..] }
            "enter" => "↩".into(), "backspace" => "⌫".into(), "delete" => "⌦".into(), "tab" => "⇥".into(),
            "up" => "↑".into(), "down" => "↓".into(), "left" => "←".into(), "right" => "→".into(),
            k if k.chars().count() == 1 => k.to_uppercase(),
            k => { let mut c = k.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
        });
        out
    }).collect()
}
fn sequence(key: &str) -> anyhow::Result<Vec<Keystroke>> {
    key.split_whitespace().map(|k| parse_key(k).map_err(Into::into)).collect()
}
fn overlaps(a: &[Keystroke], b: &[Keystroke]) -> bool {
    !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a))
}
fn conflicts(s: &Shortcuts, id: &str, key: &str) -> Vec<String> {
    let Ok(parsed) = sequence(key) else { return vec![] };
    let contexts: Vec<_> = s.base.iter().filter(|b| b.action().name() == id).map(|b| b.predicate().map(|p| p.to_string())).collect();
    let mut found = vec![];
    for b in &s.base {
        let name = b.action().name();
        if name == id || found.iter().any(|n| n == name) { continue; }
        let other = s.custom.get(name).cloned().unwrap_or_else(|| b.keystrokes().iter().map(unparse).collect::<Vec<_>>().join(" "));
        let same_context = contexts.contains(&b.predicate().map(|p| p.to_string()));
        if (label(name).is_some() || same_context || is_global(id)) && sequence(&other).is_ok_and(|other| overlaps(&parsed, &other)) {
            found.push(name.to_string());
        }
    }
    found
}
fn change(id: &str, key: Option<String>, cx: &mut App) -> anyhow::Result<()> {
    let s = cx.global::<Shortcuts>();
    let mut custom = s.custom.clone();
    let key = key.unwrap_or_else(|| default_key(s, id));
    let parsed = sequence(&key)?;
    if !parsed.is_empty() {
        anyhow::ensure!(parsed.len() <= if is_global(id) { 1 } else { 4 }, tr("应用快捷键最多四组，全局快捷键只支持一组", "Use up to four strokes, or one for a global shortcut"));
        let m = parsed[0].modifiers;
        anyhow::ensure!(m.platform || m.control || m.alt, first_group_hint());
        if cfg!(target_os = "macos") {
            let global = s.custom.get("global").map(String::as_str).unwrap_or(GLOBAL_DEFAULT);
            if id != "global" {
                anyhow::ensure!(!overlaps(&parsed, &sequence(global)?), tr("与全局快速新建快捷键冲突，请先修改全局快捷键", "Change the global quick note shortcut first"));
            }
            let last = s.custom.get(LAST_ID).map(String::as_str).unwrap_or(LAST_DEFAULT);
            if id != LAST_ID {
                anyhow::ensure!(!overlaps(&parsed, &sequence(last)?), tr("与全局打开上次文档的快捷键冲突，请先修改那一项", "Change the shortcut for opening the last document first"));
            }
            let toggle = s.custom.get(TOGGLE_ID).map(String::as_str).unwrap_or(TOGGLE_DEFAULT);
            if id != TOGGLE_ID {
                anyhow::ensure!(!overlaps(&parsed, &sequence(toggle)?), tr("与全局显示 / 隐藏 Oh My Notes 的快捷键冲突，请先修改那一项", "Change the shortcut for showing and hiding Oh My Notes first"));
            }
        }
    }
    for other in conflicts(s, id, &key) { custom.insert(other, String::new()); }
    store(&mut custom, id, &key, &default_key(s, id));
    let old = stored(&s.custom, id, &default_key(s, id));
    let set = |key: &str, cx: &mut App| match id { "global" => crate::quick_note::set_hotkey(key, cx), LAST_ID => crate::quick_note::set_last_hotkey(key, cx), TOGGLE_ID => crate::quick_note::set_toggle_hotkey(key, cx), _ => Ok(()) };
    set(&key, cx)?;
    if let Err(e) = write(&custom) { let _ = set(&old, cx); return Err(e); }
    cx.global_mut::<Shortcuts>().custom = custom;
    rebuild(cx);
    crate::app::set_menus(cx);
    cx.refresh_windows();
    Ok(())
}
fn write(custom: &BTreeMap<String, String>) -> anyhow::Result<()> {
    use std::io::Write;
    let dst = path();
    if let Some(parent) = dst.parent() { fdl_core::vfs::create_dir_all(parent)?; }
    let tmp = dst.with_extension("json.tmp");
    let mut f = fdl_core::vfs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(custom)?)?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, dst)?;
    Ok(())
}
impl Workspace {
    pub(crate) fn cancel_shortcut_recording(&mut self, cx: &mut Context<Self>) {
        self.shortcut_strokes.clear();
        if self.shortcut_recording.take().is_some() {
            rebuild(cx);
            crate::quick_note::register(cx);
        }
    }

    pub(crate) fn start_recording(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.shortcut_recording = Some(id.to_string());
        self.shortcut_error = None;
        crate::quick_note::suspend_hotkey();
        window.focus(&self.focus, cx);
        cx.clear_key_bindings();
        cx.notify();
    }

    pub(crate) fn reset_shortcut(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.shortcut_error = change(id, None, cx).err().map(|e| (id.to_string(), e.to_string()));
        rebuild(cx);
        cx.notify();
    }

    fn reset_all_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        let mut custom: BTreeMap<String, String> = cx.global::<Shortcuts>().custom.iter().filter(|(k, _)| is_global(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        if cfg!(target_os = "macos") {
            let defaults = Shortcuts { base: cx.global::<Shortcuts>().base.clone(), custom: custom.clone() };
            let global_key = custom.get("global").map(String::as_str).unwrap_or(GLOBAL_DEFAULT).to_string();
            for other in conflicts(&defaults, "global", &global_key) { custom.insert(other, String::new()); }
            let last_key = custom.get(LAST_ID).map(String::as_str).unwrap_or(LAST_DEFAULT).to_string();
            for other in conflicts(&defaults, LAST_ID, &last_key) { custom.insert(other, String::new()); }
            let toggle_key = custom.get(TOGGLE_ID).map(String::as_str).unwrap_or(TOGGLE_DEFAULT).to_string();
            for other in conflicts(&defaults, TOGGLE_ID, &toggle_key) { custom.insert(other, String::new()); }
        }
        match write(&custom) {
            Ok(()) => { cx.global_mut::<Shortcuts>().custom = custom; self.shortcut_error = None; }
            Err(e) => self.shortcut_error = Some((String::new(), e.to_string())),
        }
        rebuild(cx);
        crate::app::set_menus(cx);
        cx.refresh_windows();
        cx.notify();
    }

    fn save_recorded_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.shortcut_recording.clone() else { return };
        if self.shortcut_strokes.is_empty() { return; }
        match change(&id, Some(self.shortcut_strokes.join(" ")), cx) {
            Ok(()) => { self.cancel_shortcut_recording(cx); self.shortcut_error = None; }
            Err(e) => { self.shortcut_error = Some((id, e.to_string())); cx.clear_key_bindings(); }
        }
        cx.notify();
    }

    fn clear_shortcut(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        self.shortcut_error = change(id, Some(String::new()), cx).err().map(|e| (id.to_string(), e.to_string()));
        cx.notify();
    }

    pub(crate) fn record_shortcut(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.shortcut_recording.clone() else { return false };
        cx.stop_propagation();
        if ev.is_held { return true; }
        let plain = ev.keystroke.modifiers == Modifiers::default();
        if plain && ev.keystroke.key == "escape" { self.cancel_shortcut_recording(cx); cx.notify(); return true; }
        if plain && ev.keystroke.key == "enter" { self.save_recorded_shortcut(cx); return true; }
        if plain && ev.keystroke.key == "backspace" { self.shortcut_strokes.pop(); self.shortcut_error = None; cx.notify(); return true; }
        if matches!(ev.keystroke.key.as_str(), "shift" | "alt" | "ctrl" | "cmd" | "fn" | "control" | "platform" | "function") { return true; }
        self.shortcut_error = None;
        let m = ev.keystroke.modifiers;
        if self.shortcut_strokes.is_empty() && !(m.platform || m.control || m.alt) {
            self.shortcut_error = Some((id, first_group_hint().into()));
        } else if self.shortcut_strokes.len() >= if is_global(&id) { 1 } else { 4 } {
            self.shortcut_error = Some((id, tr("已达到组合键上限，请保存或按退格修改", "Save or press Backspace to edit the sequence").into()));
        } else { self.shortcut_strokes.push(unparse(&ev.keystroke)); }
        cx.notify(); true
    }

    fn shortcut_recorder(&self, cx: &mut Context<Self>) -> AnyElement {
        let key = self.shortcut_strokes.join(" ");
        let id = self.shortcut_recording.as_deref().unwrap_or("");
        let replaced = conflicts(cx.global::<Shortcuts>(), id, &key).iter().map(|n| label(n).unwrap_or(n).to_string()).collect::<Vec<_>>();
        let desc_px = crate::settings::settings_secondary_px();
        let desc_lh = crate::settings::settings_secondary_lh();
        div().flex().flex_col().gap(px(6.)).py(px(6.))
            .child(div().text_size(px(desc_px)).line_height(px(desc_lh)).text_color(Theme::text_caption()).child(if is_global(id) {
                tr("按下组合键，回车保存 · Esc 取消 · 退格重录", "Press a shortcut, Enter to save · Esc to cancel · Backspace to edit")
            } else { tr("连续输入最多四组，回车保存 · Esc 取消 · 退格修改", "Record up to four strokes, Enter to save · Esc to cancel · Backspace to edit") }))
            .when(!replaced.is_empty(), |d| d.child(div().text_size(px(desc_px)).line_height(px(desc_lh)).text_color(Theme::text_caption()).child(format!("{}{}", tr("保存后将取消以下快捷键绑定：", "Saving will unbind: "), replaced.join("、")))))
            .child(div().flex().gap(px(8.))
                .when(!key.is_empty(), |d| d.child(crate::settings::link_button("shortcut-save", tr("保存", "Save")).on_click(cx.listener(|w, _, _, cx| w.save_recorded_shortcut(cx)))))
                .child(crate::settings::link_button("shortcut-cancel", tr("取消", "Cancel")).on_click(cx.listener(|w, _, _, cx| { w.cancel_shortcut_recording(cx); cx.notify(); }))))
            .into_any_element()
    }

    pub(crate) fn shortcut_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let customized = cx.try_global::<Shortcuts>().is_some_and(|s| s.custom.keys().any(|k| !is_global(k)));
        div().flex_none().flex().items_center().gap(px(8.))
            .when(customized, |d| d.child(crate::settings::link_button("shortcuts-reset-all", tr("全部恢复默认", "Reset all")).on_click(cx.listener(|w, _, _, cx| w.reset_all_shortcuts(cx)))))
            .child(crate::design::Field::new("shortcuts-search").sized(crate::design::FieldSize::Sm).w(px(200.))
                .child(crate::design::icon("search", 14., crate::design::color::muted_foreground()))
                .child(div().flex_1().min_w_0().child(self.settings_filter.clone())))
            .into_any_element()
    }

    pub(crate) fn shortcut_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.settings_filter.read(cx).query().trim().to_lowercase();
        let customized = cx.try_global::<Shortcuts>().map(|s| s.custom.keys().filter(|k| !is_global(k)).cloned().collect::<Vec<_>>()).unwrap_or_default();
        let mut groups: Vec<Vec<AnyElement>> = (0..GROUPS.len()).map(|_| vec![]).collect();
        let title_px = crate::settings::settings_primary_px();
        let title_lh = crate::settings::settings_primary_lh();
        let desc_px = crate::settings::settings_secondary_px();
        let desc_lh = crate::settings::settings_secondary_lh();
        let row_min_h = 28. + (title_px - 13.).max(0.) * 2.;
        for (id, title, key) in rows(cx).into_iter().filter(|(id, _, _)| !is_global(id)) {
            let Some((g, zh, en)) = info(&id) else { continue };
            if !q.is_empty() && ![zh.to_lowercase(), en.to_lowercase(), pretty(&key).to_lowercase(), key.to_lowercase()].iter().any(|s| s.contains(&q)) && !fdl_core::spell::matches(zh, &q) { continue; }
            let recording = self.shortcut_recording.as_ref() == Some(&id);
            let error = self.shortcut_error.as_ref().filter(|(e, _)| *e == id).map(|(_, m)| m.clone());
            let is_custom = customized.contains(&id);
            let (rec, reset, clear) = (id.clone(), id.clone(), id.clone());
            let shown_key = if recording { self.shortcut_strokes.join(" ") } else { key.clone() };
            groups[g].push(div().group("shortcut-row").w_full().px(px(16.)).py(px(7.)).flex().flex_col().gap(px(2.))
                .child(div().w_full().min_h(px(row_min_h)).flex().items_center().gap(px(12.))
                    .child(div().flex_1().min_w_0().text_size(px(title_px)).line_height(px(title_lh)).font_weight(FontWeight::MEDIUM).child(title))
                    .when(is_custom && !recording, |d| d.child(crate::settings::link_button(SharedString::from(format!("reset-{reset}")), tr("恢复默认", "Reset"))
                        .on_click(cx.listener(move |w, _, _, cx| w.reset_shortcut(&reset, cx)))))
                    .when(!recording && !key.is_empty(), |d| d.child(clear_button(SharedString::from(format!("clear-{clear}"))).on_click(cx.listener(move |w, _, _, cx| w.clear_shortcut(&clear, cx)))))
                    .child(crate::settings::keycap(SharedString::from(id.clone()), &shown_key, recording)
                        .on_click(cx.listener(move |w, _, window, cx| w.start_recording(&rec, window, cx)))))
                .when(recording, |d| d.child(self.shortcut_recorder(cx)))
                .children(error.map(|e| div().text_size(px(desc_px)).line_height(px(desc_lh)).text_color(Theme::danger()).child(e)))
                .into_any_element());
        }
        let empty = groups.iter().all(|g| g.is_empty());
        let general_error = self.shortcut_error.as_ref().filter(|(id, _)| id.is_empty()).map(|(_, e)| e.clone());
        let global = global_key();
        let last = key_of(cx, LAST_ID);
        let toggle = key_of(cx, TOGGLE_ID);
        let matches = |zh: &str, en: &str, key: &str| q.is_empty() || [zh.to_lowercase(), en.to_lowercase(), key.to_lowercase()].iter().any(|s| s.contains(&q)) || fdl_core::spell::matches(zh, &q);
        let show_global = cfg!(target_os = "macos") && (matches("快速新建笔记", "Quick note", &pretty(&global)) || matches("打开上次使用的文档", "Open last used document", &pretty(&last)) || matches("显示 / 隐藏 Oh My Notes", "Show / hide Oh My Notes", &pretty(&toggle)));
        let empty = empty && !show_global;
        let global_row = |id: &'static str, n: u32, title: &'static str, key: String, default: &'static str, cx: &mut Context<Self>| {
            let recording = self.shortcut_recording.as_deref() == Some(id);
            let error = self.shortcut_error.as_ref().filter(|(e, _)| e == id).map(|(_, e)| e.clone())
                .or_else(|| (!key.is_empty()).then(|| crate::quick_note::hotkey_error(n)).flatten());
            div().group("shortcut-row").w_full().px(px(16.)).py(px(7.)).flex().flex_col().gap(px(2.))
                .child(div().w_full().min_h(px(row_min_h)).flex().items_center().gap(px(12.))
                    .child(div().flex_1().min_w_0().text_size(px(title_px)).line_height(px(title_lh)).font_weight(FontWeight::MEDIUM).child(title))
                    .when(key != default && !recording, |d| d.child(crate::settings::link_button(SharedString::from(format!("{id}-reset")), tr("恢复默认", "Reset")).on_click(cx.listener(move |w, _, _, cx| w.reset_shortcut(id, cx)))))
                    .when(!recording && !key.is_empty(), |d| d.child(clear_button(SharedString::from(format!("{id}-clear"))).on_click(cx.listener(move |w, _, _, cx| w.clear_shortcut(id, cx)))))
                    .child(crate::settings::keycap(SharedString::from(format!("{id}-key")), &if recording { self.shortcut_strokes.join(" ") } else { key }, recording).on_click(cx.listener(move |w, _, window, cx| w.start_recording(id, window, cx)))))
                .when(recording, |d| d.child(self.shortcut_recorder(cx)))
                .children(error.map(|e| div().text_size(px(desc_px)).line_height(px(desc_lh)).text_color(Theme::danger()).child(e)))
                .into_any_element()
        };
        let global_group = crate::settings::group("shortcuts-global", Some(tr("全局", "Global")), vec![
            global_row("global", 1, tr("快速新建笔记", "Quick note"), global, GLOBAL_DEFAULT, cx),
            global_row(LAST_ID, 2, tr("打开上次使用的文档", "Open last used document"), last, LAST_DEFAULT, cx),
            global_row(TOGGLE_ID, 3, tr("显示 / 隐藏 Oh My Notes", "Show / hide Oh My Notes"), toggle, TOGGLE_DEFAULT, cx),
        ]);
        div().w_full().flex().flex_col().gap(px(crate::design::geo().section_gap))
            .children(general_error.map(|e| div().px(px(4.)).text_size(px(desc_px)).line_height(px(desc_lh)).text_color(Theme::danger()).child(e)))
            .when(show_global, |d| d.child(global_group))
            .when(empty, |d| d.child(div().py(px(40.)).flex().justify_center().text_size(px(title_px)).line_height(px(title_lh)).text_color(Theme::text_caption()).child(tr("没有匹配的快捷键", "No matching shortcuts"))))
            .children(groups.into_iter().enumerate().filter(|(_, rows)| !rows.is_empty()).map(|(g, rows)| crate::settings::group(("shortcuts-group", g), Some(tr(GROUPS[g].0, GROUPS[g].1)), rows)))
            .into_any_element()
    }
}

#[cfg(test)]
mod key_text_tests {
    use super::windows_keys as w;
    #[test]
    fn mac_key_text_reads_as_windows_keys() {
        assert_eq!(w("<code>⌘ ⌥ 1</code>"), "<code>Ctrl+Alt+1</code>");
        assert_eq!(w("<code>⌘ +</code> / <code>⌘ -</code>"), "<code>Ctrl++</code> / <code>Ctrl+-</code>");
        assert_eq!(w("<code>⌘ ⇧ &gt;</code>"), "<code>Ctrl+Shift+&gt;</code>");
        assert_eq!(w("<code>⌃ ⇧ ↑</code>, <code>⇧ Tab</code>, <code>⌘ Enter</code>"), "<code>Ctrl+Shift+↑</code>, <code>Shift+Tab</code>, <code>Ctrl+Enter</code>");
        assert_eq!(w("⌘ + Shift + 7"), "Ctrl + Shift + 7");
        assert_eq!(w("⌘ + Control + C"), "Ctrl + Shift + C");
        assert_eq!(w("⌘ ⌃ C"), "Ctrl+Shift+C");
        assert_eq!(w("搜索(⌘ + J)"), "搜索(Ctrl + J)");
        assert_eq!(w("⌘ + click"), "Ctrl + click");
        assert_eq!(w("⌘ + 点击"), "Ctrl + 点击");
        assert_eq!(w("⌘ + ⌥ + Home"), "Ctrl + Alt + Home");
        assert_eq!(w("⌘C / ⌘X / ⌘V"), "Ctrl+C / Ctrl+X / Ctrl+V");
        assert_eq!(w("⌘⇧← / ⌘⇧↓"), "Shift+Home / Ctrl+Shift+End");
        assert_eq!(w("按 ⌘ N 新建，⌘ ,"), "按 Ctrl+N 新建，Ctrl+,");
        assert_eq!(w("Quick new (⌘N)"), "Quick new (Ctrl+N)");
        assert_eq!(w("On macOS, <code>⌘ ⌃ ⇧ 4</code>"), "On macOS, <code>⌘ ⌃ ⇧ 4</code>");
        assert_eq!(w("Shift + Tab and Control"), "Shift + Tab and Control");
    }
}
