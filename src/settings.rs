use fdl_core::vfs::PathExt as _;
use crate::{app::{View, Workspace}, theme::{self, Theme}, themes, ui};
use crate::design::{Badge, Button, ButtonSize, Card, Dialog, Field, FieldSize, MenuItem, MenuLabel, Popover, Radio, Segment, Segmented, Separator, Slider, Switch, color, menu, scrim};
use crate::ui::{TitleBarExt, TipExt};
use crate::design::Pointer;
use crate::input::{TextField, TextFieldEvent};
use crate::sidebar as sb;
use gpui::{prelude::FluentBuilder, *};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

static FEISHU: AtomicBool = AtomicBool::new(false);
static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);
static MOTION_HIGH: AtomicBool = AtomicBool::new(false);
static SMOOTH_CARET: AtomicBool = AtomicBool::new(false);
static TYPEWRITER: AtomicBool = AtomicBool::new(false);
static DOC_INFO: AtomicBool = AtomicBool::new(false);
static DOC_PROPS: AtomicBool = AtomicBool::new(false);
static PARAGRAPH_FOCUS: AtomicBool = AtomicBool::new(false);
static INSERT_TILES: AtomicBool = AtomicBool::new(false);
static TITLE_MODE: AtomicU8 = AtomicU8::new(0);
static PAGE_WIDTH: AtomicU8 = AtomicU8::new(0);
static PREFS: RwLock<Option<Preferences>> = RwLock::new(None);

pub fn feishu() -> bool {
    #[cfg(test)]
    if let Some(f) = crate::themes::test_base() { return f }
    FEISHU.load(Ordering::Relaxed)
}
pub(crate) fn set_base(feishu: bool) { FEISHU.store(feishu, Ordering::Relaxed); }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { En, Zh, ZhTw, Ja, Ko, Fr, Es, Ar, Tr, Vi }

impl Lang {
    pub const ALL: [Lang; 10] = [Lang::En, Lang::Zh, Lang::ZhTw, Lang::Ja, Lang::Ko, Lang::Fr, Lang::Es, Lang::Ar, Lang::Tr, Lang::Vi];
    pub fn code(self) -> &'static str { match self { Lang::Zh => "zh", Lang::ZhTw => "zh-TW", Lang::En => "en", Lang::Ja => "ja", Lang::Ko => "ko", Lang::Fr => "fr", Lang::Es => "es", Lang::Ar => "ar", Lang::Tr => "tr", Lang::Vi => "vi" } }
    pub fn name(self) -> &'static str { match self { Lang::Zh => "简体中文", Lang::ZhTw => "繁體中文", Lang::En => "English", Lang::Ja => "日本語", Lang::Ko => "한국어", Lang::Fr => "Français", Lang::Es => "Español", Lang::Ar => "العربية", Lang::Tr => "Türkçe", Lang::Vi => "Tiếng Việt" } }
}

pub fn lang() -> Lang { Lang::ALL.get(LANG.load(Ordering::Relaxed) as usize).copied().unwrap_or(Lang::En) }
pub fn english() -> bool { lang() != Lang::Zh }
pub fn motion_high() -> bool { MOTION_HIGH.load(Ordering::Relaxed) }
pub fn smooth_caret() -> bool { SMOOTH_CARET.load(Ordering::Relaxed) && !crate::reduce_motion::on() }
pub fn typewriter() -> bool { TYPEWRITER.load(Ordering::Relaxed) }
pub fn title_mode() -> u8 { TITLE_MODE.load(Ordering::Relaxed) }
fn title_mode_of(pref: &str) -> u8 { match pref { "small" => 1, "hidden" => 2, _ => 0 } }
pub fn page_width() -> crate::store::PageWidth { [crate::store::PageWidth::Standard, crate::store::PageWidth::Wide, crate::store::PageWidth::Full][PAGE_WIDTH.load(Ordering::Relaxed) as usize % 3] }
fn page_width_of(pref: &str) -> u8 { match pref { "wide" => 1, "full" => 2, _ => 0 } }
pub fn doc_info() -> bool { DOC_INFO.load(Ordering::Relaxed) }
pub fn doc_props() -> bool { DOC_PROPS.load(Ordering::Relaxed) }
pub fn paragraph_focus() -> bool { PARAGRAPH_FOCUS.load(Ordering::Relaxed) }
pub fn insert_tiles() -> bool { INSERT_TILES.load(Ordering::Relaxed) }
fn outline_open_default() -> bool { true }
pub fn outline_mode_of(pref: &str) -> u8 { match pref { "open" => 1, "closed" => 2, _ => 0 } }
pub fn outline_initial_pinned_of(p: &Preferences) -> bool {
    match p.outline_mode.as_str() { "open" => true, "closed" => false, _ => p.outline_open }
}
pub fn outline_initial_pinned() -> bool { outline_initial_pinned_of(&prefs()) }
pub fn remember_outline_open(open: bool) {
    if cfg!(test) { return }
    let mut p = prefs();
    if p.outline_open == open { return }
    p.outline_open = open;
    let _ = save(&p);
}
pub fn tr(zh: &'static str, en: &'static str) -> &'static str { match lang() { Lang::Zh => zh, Lang::En => en, l => crate::l10n::get(l, zh).unwrap_or(en) } }
pub fn localized(lang: Lang, template: &str, zh: impl FnOnce() -> String, en: impl FnOnce() -> String) -> String {
    match lang { Lang::Zh => zh(), Lang::En => en(), l => crate::l10n::refill(l, template, &zh()).unwrap_or_else(en) }
}

const BROWSERS: [&str; 8] = ["Safari", "Google Chrome", "Microsoft Edge", "Firefox", "Arc", "Brave Browser", "Vivaldi", "Opera"];

const BROWSERS_SHOWN: usize = 3;

pub fn browsers() -> Vec<&'static str> {
    if !cfg!(target_os = "macos") {
        return vec![];
    }
    let user = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    BROWSERS
        .into_iter()
        .filter(|name| {
            let app = format!("{name}.app");
            Path::new("/Applications").join(&app).fs_exists() || user.as_ref().is_some_and(|u| u.join(&app).fs_exists())
        })
        .take(BROWSERS_SHOWN)
        .collect()
}

pub fn browser_at(i: usize) -> String {
    i.checked_sub(1).and_then(|i| browsers().get(i).copied()).unwrap_or_default().to_string()
}
pub fn quick_new_markdown_in(markdown_folder: bool) -> bool { quick_new_markdown(&prefs(), markdown_folder) }

fn quick_new_markdown(p: &Preferences, markdown_folder: bool) -> bool {
    match p.new_default.as_str() { "markdown" => true, "doc" => false, _ => markdown_folder || p.last_new == "markdown" }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: String,
    pub feishu: bool,
    pub english: bool,
    #[serde(default)]
    pub language: String,
    pub remote_images: bool,
    pub quick_hotkey: bool,
    pub auto_update: bool,
    pub appearance: String,
    pub update_offered: String,
    pub close_to_tray: bool,
    pub tray_hinted: bool,
    pub motion: String,
    pub new_default: String,
    pub last_new: String,
    pub search_engine: String,
    #[serde(alias = "start_home")]
    pub start_folder: bool,
    pub folder_name_unfolds: bool,
    pub browser: String,
    pub opaque_window: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_opacity: Option<f32>,
    #[serde(default)]
    pub glass_whole_app: bool,
    #[serde(default)]
    pub paper_preset: String,
    #[serde(default)]
    pub workbench_atmosphere: String,
    #[serde(default)]
    pub sidebar_density: String,
    #[serde(default)]
    pub emoji_style: String,
    #[serde(default)]
    pub hide_outline: bool,
    #[serde(default)]
    pub outline_right: bool,
    #[serde(default)]
    pub outline_mode: String,
    #[serde(default = "outline_open_default")]
    pub outline_open: bool,
    #[serde(default, alias = "comment_author")]
    pub profile_name: String,
    #[serde(default)]
    pub profile_avatar: String,
    #[serde(default)]
    pub comment_pane: String,
    #[serde(default)]
    pub sidebar_closed: bool,
    pub ui_font: String,
    pub ui_family: String,
    pub doc_family: String,
    #[serde(default)]
    pub code_family: String,
    #[serde(default)]
    pub doc_size: String,
    #[serde(default)]
    pub line_height: String,
    #[serde(default)]
    pub para_gap: String,
    #[serde(default)]
    pub title_size: String,
    #[serde(default)]
    pub page_width: String,
    pub migrate_later: u64,
    pub find_regex: bool,
    pub backspace_to_title: bool,
    #[serde(default)]
    pub cjk_spacing: bool,
    #[serde(default)]
    pub font_favorites: Vec<String>,
    #[serde(default)]
    pub recent_doc_fonts: Vec<String>,
    #[serde(default)]
    pub recent_ui_fonts: Vec<String>,
    #[serde(default)]
    pub recent_code_fonts: Vec<String>,
    #[serde(default, alias = "quick_note_root")]
    pub quick_note_folder: String,
    #[serde(default)]
    pub quick_note_path: String,
    #[serde(default)]
    pub quick_note_name: String,
    #[serde(default)]
    pub sync_proxy: String,
    #[serde(default)]
    pub local_backup_dir: String,
    #[serde(default)]
    pub local_backup_interval_hours: u32,
    #[serde(default)]
    pub local_backup_max_count: u32,
    #[serde(default)]
    pub local_backup_last_at: u64,
    #[serde(default)]
    pub quick_note_drop_empty: bool,
    pub typewriter: bool,
    pub paragraph_focus: bool,
    #[serde(default)]
    pub insert_menu: String,
    #[serde(default)]
    pub link_schemes: Vec<String>,
    pub vim: bool,
    pub vim_ime: bool,
    #[serde(rename = "check_spelling")]
    pub spell_check: bool,
    pub grammar_check: bool,
    pub spell_lang: String,
    #[serde(rename = "doc_info_row")]
    pub doc_info: bool,
    pub doc_props: bool,
    pub image_width: String,
    pub image_align: String,
    pub smooth_caret: bool,
    pub page_numbers: bool,
    pub code_wrap: bool,
    #[serde(default)]
    pub last_code_lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_code_wrap: Option<bool>,
    pub code_indent: String,
    pub md_shortcuts: bool,
    pub auto_pair: bool,
    pub smart_punct: bool,
    pub calc: bool,
    pub paste_plain: bool,
    pub custom_colors: Vec<String>,
    pub last_colors: Option<(Option<String>, Option<String>)>,
    pub color_presets: Vec<ColorPreset>,
    pub board_top_picks: std::collections::BTreeMap<String, Vec<String>>,
    pub board: crate::board::prefs::BoardPrefs,
}

pub const CUSTOM_COLORS: usize = 8;

pub fn remember_color(hex: &str) {
    let mut p = prefs();
    p.custom_colors.retain(|c| c != hex);
    p.custom_colors.insert(0, hex.into());
    p.custom_colors.truncate(CUSTOM_COLORS);
    let _ = save(&p);
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorPreset { pub text: Option<String>, pub bg: Option<String> }

pub const COLOR_PRESETS: usize = 8;

pub fn last_colors() -> (Option<String>, Option<String>) {
    prefs().last_colors.unwrap_or((None, Some("light-yellow".into())))
}

pub fn remember_last_colors(text: Option<Option<String>>, bg: Option<Option<String>>) {
    let mut p = prefs();
    let (mut t, mut b) = p.last_colors.clone().unwrap_or((None, Some("light-yellow".into())));
    if let Some(x) = text { t = x; }
    if let Some(x) = bg { b = x; }
    if p.last_colors.as_ref() == Some(&(t.clone(), b.clone())) { return; }
    p.last_colors = Some((t, b));
    let _ = save(&p);
}

pub fn last_code_lang() -> String {
    #[cfg(test)]
    { fdl_core::model::last_code_lang() }
    #[cfg(not(test))]
    {
        let l = prefs().last_code_lang;
        if l.trim().is_empty() { fdl_core::lang::PLAIN.into() } else { l }
    }
}

pub fn remember_code_lang(lang: &str) {
    let lang = fdl_core::lang::exact(lang).unwrap_or(lang);
    fdl_core::model::set_last_code_lang(lang);
    if cfg!(test) { return; }
    let mut p = prefs();
    if p.last_code_lang == lang { return; }
    p.last_code_lang = lang.into();
    let _ = save(&p);
}

pub fn remember_code_wrap(on: bool) {
    fdl_core::model::set_last_code_wrap(Some(on));
    if cfg!(test) { return; }
    let mut p = prefs();
    if p.last_code_wrap == Some(on) { return; }
    p.last_code_wrap = Some(on);
    let _ = save(&p);
}

pub fn add_color_preset(c: ColorPreset) -> bool {
    let mut p = prefs();
    if (c.text.is_none() && c.bg.is_none()) || p.color_presets.contains(&c) || p.color_presets.len() >= COLOR_PRESETS { return false; }
    p.color_presets.push(c);
    save(&p).is_ok()
}

pub fn remove_color_preset(i: usize) {
    let mut p = prefs();
    if i < p.color_presets.len() { p.color_presets.remove(i); let _ = save(&p); }
}

const MIGRATE_ASK_EVERY: u64 = 7 * 24 * 3600;
fn unix_now() -> u64 { web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

pub fn migrate_later() {
    let mut p = prefs();
    p.migrate_later = unix_now();
    let _ = save(&p);
}

pub fn migrate_ask_due() -> bool { unix_now().saturating_sub(prefs().migrate_later) >= MIGRATE_ASK_EVERY }

fn lang_for_locale(locale: &str) -> Option<Lang> {
    let mut parts = locale.split(['.', '@']).next().unwrap_or("").split(['-', '_']);
    let base = parts.next()?.to_ascii_lowercase();
    if base.is_empty() { return None; }
    if base == "zh" {
        let rest: Vec<String> = parts.map(str::to_ascii_lowercase).collect();
        let trad = rest.iter().find(|p| *p == "hans" || *p == "hant").map_or_else(|| rest.iter().any(|p| matches!(p.as_str(), "tw" | "hk" | "mo")), |s| s == "hant");
        return Some(if trad { Lang::ZhTw } else { Lang::Zh });
    }
    Lang::ALL.into_iter().find(|l| l.code() == base)
}

fn system_lang() -> Lang {
    sys_locale::get_locales().find_map(|l| lang_for_locale(&l)).unwrap_or(Lang::En)
}

impl Default for Preferences {
    fn default() -> Self {
        let lang = system_lang();
        Preferences { theme: String::new(), feishu: true, english: lang != Lang::Zh, language: lang.code().into(), remote_images: true, quick_hotkey: true, auto_update: true, appearance: String::new(), update_offered: String::new(), close_to_tray: true, tray_hinted: false, motion: String::new(), new_default: String::new(), last_new: String::new(), search_engine: String::new(), start_folder: false, folder_name_unfolds: true, browser: String::new(), opaque_window: false, glass_opacity: None, glass_whole_app: false, paper_preset: String::new(), workbench_atmosphere: String::new(), sidebar_density: String::new(), emoji_style: String::new(), hide_outline: false, outline_right: false, outline_mode: String::new(), outline_open: true, profile_name: String::new(), profile_avatar: String::new(), comment_pane: String::new(), sidebar_closed: false, ui_font: String::new(), ui_family: String::new(), doc_family: String::new(), code_family: String::new(), doc_size: String::new(), line_height: String::new(), para_gap: String::new(), title_size: String::new(), page_width: String::new(), migrate_later: 0, find_regex: false, backspace_to_title: true, cjk_spacing: false, font_favorites: vec![], recent_doc_fonts: vec![], recent_ui_fonts: vec![], recent_code_fonts: vec![], quick_note_folder: String::new(), quick_note_path: String::new(), quick_note_name: String::new(), quick_note_drop_empty: false, sync_proxy: String::new(), local_backup_dir: String::new(), local_backup_interval_hours: 0, local_backup_max_count: 0, local_backup_last_at: 0, typewriter: false, paragraph_focus: false, insert_menu: String::new(), link_schemes: vec![], vim: false, vim_ime: true, spell_check: false, grammar_check: false, spell_lang: String::new(), doc_info: false, doc_props: false, smooth_caret: false, page_numbers: false, image_width: String::new(), image_align: String::new(), code_wrap: false, last_code_lang: String::new(), last_code_wrap: None, code_indent: String::new(), md_shortcuts: true, auto_pair: false, smart_punct: false, calc: false, paste_plain: false, custom_colors: vec![], last_colors: None, color_presets: vec![], board_top_picks: Default::default(), board: Default::default() }
    }
}

impl Preferences {
    pub fn theme_id(&self) -> String {
        if !self.theme.is_empty() { self.theme.clone() } else if self.feishu { "feishu".into() } else { "craft".into() }
    }
    pub fn lang(&self) -> Lang {
        if matches!(self.language.as_str(), "zh-TW" | "zh-Hant") { return Lang::ZhTw; }
        Lang::ALL.into_iter().find(|l| l.code() == self.language).unwrap_or(if self.english { Lang::En } else { Lang::Zh })
    }
    pub fn set_lang(&mut self, lang: Lang) {
        self.language = lang.code().into();
        self.english = lang != Lang::Zh;
    }
    pub fn effective_glass_opacity(&self) -> f32 {
        match self.glass_opacity {
            Some(v) if v.is_finite() => v.clamp(0., 1.),
            _ if self.opaque_window => 1.0,
            _ => theme::DEFAULT_GLASS_OPACITY,
        }
    }
    pub fn effective_code_wrap(&self) -> bool {
        self.last_code_wrap.unwrap_or(self.code_wrap)
    }
    pub fn toggle_code_wrap(&mut self) {
        self.code_wrap = !self.effective_code_wrap();
        self.last_code_wrap = None;
    }
}

pub fn sidebar_density_px_of(pref: &str) -> f32 {
    match pref.trim() {
        "compact" => crate::sidebar::DENSITY_COMPACT,
        "comfortable" => crate::sidebar::DENSITY_COMFORTABLE,
        _ => crate::sidebar::DENSITY_DEFAULT,
    }
}

fn path() -> std::path::PathBuf { crate::store::Store::settings_dir().join("preferences.json") }

pub(crate) fn show_lang(lang: Lang) {
    let mut p = prefs();
    p.set_lang(lang);
    apply(p);
}

pub fn load() {
    *STAMP.lock().unwrap() = stamp();
    #[cfg(test)]
    let p = {
        let mut p = if std::env::var_os("OH_MY_NOTES_HOME").is_some() || std::env::var_os("OH_MY_NOTE_HOME").is_some() {
            fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice::<Preferences>(&b).ok()).unwrap_or_default()
        } else {
            Preferences::default()
        };
        p.set_lang(Lang::En);
        p
    };
    #[cfg(not(test))]
    let p = fdl_core::vfs::read(path()).ok().and_then(|b| serde_json::from_slice::<Preferences>(&b).ok()).unwrap_or_default();
    apply(p);
}

pub(crate) fn set_has_folders(_on: bool) {}

pub(crate) fn top_switched(cx: &mut App) {
    let now_dirs = (themes::dir(), themes::legacy_dir());
    let dirs_changed = {
        let mut prev = THEMES_DIR.lock().unwrap();
        if *prev != now_dirs { *prev = now_dirs; true } else { false }
    };
    if dirs_changed {
        crate::disk_watch::look_again();
        themes::load(&prefs().theme_id(), themes::all_loaded(), || cx.text_system().all_font_names());
        check_fonts(cx);
    }
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |ws, _, cx| {
                ws.history_retention_days = ws.store.history_retention_days();
                if dirs_changed { refresh_all(ws, cx); } else { cx.notify(); }
            });
        }
    }
}
static THEMES_DIR: std::sync::Mutex<(std::path::PathBuf, Option<std::path::PathBuf>)> = std::sync::Mutex::new((std::path::PathBuf::new(), None));

fn apply(p: Preferences) {
    FEISHU.store(p.feishu, Ordering::Relaxed);
    LANG.store(p.lang() as u8, Ordering::Relaxed);
    if fdl_core::natural::collation() != fdl_core::natural::Collation::of(p.lang().code()) {
        fdl_core::natural::set_language(p.lang().code());
        crate::folder_page::names_resorted();
    }
    crate::model::set_untitled(translate(crate::model::UNTITLED, p.lang()));
    MOTION_HIGH.store(p.motion == "high", Ordering::Relaxed);
    SMOOTH_CARET.store(p.smooth_caret, Ordering::Relaxed);
    TYPEWRITER.store(p.typewriter, Ordering::Relaxed);
    fdl_core::model::set_code_wrap(p.code_wrap);
    fdl_core::model::set_last_code_lang(&p.last_code_lang);
    fdl_core::model::set_last_code_wrap(p.last_code_wrap);
    DOC_INFO.store(p.doc_info, Ordering::Relaxed);
    DOC_PROPS.store(p.doc_props, Ordering::Relaxed);
    PARAGRAPH_FOCUS.store(p.paragraph_focus, Ordering::Relaxed);
    INSERT_TILES.store(p.insert_menu == "tiles", Ordering::Relaxed);
    TITLE_MODE.store(title_mode_of(&p.title_size), Ordering::Relaxed);
    PAGE_WIDTH.store(page_width_of(&p.page_width), Ordering::Relaxed);
    VIM.store(p.vim, Ordering::Relaxed);
    VIM_IME.store(p.vim_ime, Ordering::Relaxed);
    SPELL_CHECK.store(p.spell_check, Ordering::Relaxed);
    GRAMMAR_CHECK.store(p.grammar_check, Ordering::Relaxed);
    *SPELL_LANG.write().unwrap_or_else(|e| e.into_inner()) = p.spell_lang.clone();
    themes::select(&p.theme_id());
    themes::set_paper_preset(&p.paper_preset);
    themes::set_workbench_atmosphere(&p.workbench_atmosphere);
    themes::set_doc_font(&p.doc_family);
    themes::set_doc_size(&p.doc_size);
    themes::set_spacing(&p.line_height, &p.para_gap);
    themes::set_code_font(&p.code_family);
    theme::set_ui_family(&p.ui_family);
    theme::set_ui_font(&p.ui_font);
    theme::set_glass_opacity_live(p.effective_glass_opacity());
    theme::set_glass_whole_app_live(p.glass_whole_app);
    crate::sidebar::set_density_px(sidebar_density_px_of(&p.sidebar_density));
    *PREFS.write().unwrap() = Some(p);
}

pub fn check_fonts(cx: &App) {
    crate::fonts::check_cjk_punct(cx);
    let p = prefs();
    if p.ui_family.trim().is_empty() && p.doc_family.trim().is_empty() && p.code_family.trim().is_empty() { return }
    crate::fonts::families(cx);
    load_downloaded(&p.doc_family, cx);
    crate::fonts::probe(&p.doc_family, cx);
    crate::fonts::probe(&p.ui_family, cx);
    themes::set_doc_font(&p.doc_family);
    themes::set_code_font(&p.code_family);
    theme::set_ui_family(&p.ui_family);
}

fn load_downloaded(family: &str, cx: &App) {
    use crate::font_downloads as fd;
    let Some(e) = fd::by_family(family) else { return };
    if fd::register(&e.id, cx.text_system()) { crate::fonts::added(&e.family); return }
    if fd::on_disk(&e.id) { fd::want(&e.id, fd::Mode::Cache); }
}

static PENDING_DOC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn font_changed(cx: &mut App) {
    use crate::font_downloads as fd;
    let c = cx.global::<fd::Changed>().clone();
    let Some(e) = fd::entry(&c.id) else { return };
    let pending = { let mut p = PENDING_DOC.lock().unwrap(); if p.as_deref() == Some(c.id.as_str()) { p.take() } else { None } };
    let uses = prefs().doc_family.eq_ignore_ascii_case(&e.family);
    let ws = cx.active_window().or_else(|| cx.windows().first().copied()).and_then(|w| w.downcast::<Workspace>());
    if !c.ok && c.error.is_none() && pending.is_some() {
        *PENDING_DOC.lock().unwrap() = pending;
        fd::want(&c.id, fd::Mode::Now);
        return;
    }
    if !c.ok {
        if pending.is_some() && let Some(w) = ws {
            let msg = crate::localized_format!("{} 下载失败，继续使用原来的字体：{}", "Downloading {} failed; the current font stays: {}", e.name(), c.error.clone().unwrap_or_default());
            let _ = w.update(cx, |ws, _, cx| ws.show_toast_kind(ui::ToastKind::Error, &msg, cx));
        }
        return;
    }
    if !(uses || pending.is_some()) { return }
    fd::register(&e.id, cx.text_system());
    crate::fonts::added(&e.family);
    let family = e.family.clone();
    match (pending, ws) {
        (Some(_), Some(w)) => { let _ = w.update(cx, |ws, _, cx| ws.set_pref(|p| p.doc_family = family, cx)); }
        _ => {
            crate::fonts::probe(&family, cx);
            themes::set_doc_font(&family);
            for w in cx.windows() {
                if let Some(h) = w.downcast::<Workspace>() { let _ = h.update(cx, |ws, _, cx| refresh_all(ws, cx)); }
            }
        }
    }
}

pub fn apply_appearance(pref: &str) {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::{class, msg_send, sel, sel_impl};
        use objc::runtime::Object;
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let name = match pref { "light" => Some(c"NSAppearanceNameAqua"), "dark" => Some(c"NSAppearanceNameDarkAqua"), _ => None };
        let look: *mut Object = match name {
            Some(n) => { let s: *mut Object = msg_send![class!(NSString), stringWithUTF8String: n.as_ptr()]; msg_send![class!(NSAppearance), appearanceNamed: s] }
            None => std::ptr::null_mut(),
        };
        let _: () = msg_send![app, setAppearance: look];
    }
    #[cfg(not(target_os = "macos"))]
    let _ = pref;
}

pub fn sync_dark(cx: &App) -> bool {
    let on = match prefs().appearance.as_str() {
        "light" => false,
        "dark" => true,
        _ => matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    let changed = theme::set_dark(on);
    if changed { themes::touch(); }
    changed
}

static VIM: AtomicBool = AtomicBool::new(false);
static VIM_IME: AtomicBool = AtomicBool::new(true);
pub fn vim() -> bool { VIM.load(Ordering::Relaxed) }
pub fn vim_ime() -> bool { VIM_IME.load(Ordering::Relaxed) }
static SPELL_CHECK: AtomicBool = AtomicBool::new(false);
static GRAMMAR_CHECK: AtomicBool = AtomicBool::new(false);
static SPELL_LANG: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
pub fn spell_check() -> bool { SPELL_CHECK.load(Ordering::Relaxed) }
pub fn grammar_check() -> bool { GRAMMAR_CHECK.load(Ordering::Relaxed) }
pub fn spell_lang() -> String { SPELL_LANG.read().unwrap_or_else(|e| e.into_inner()).clone() }

pub fn prefs() -> Preferences {
    if PREFS.read().unwrap().is_none() { load(); }
    PREFS.read().unwrap().clone().unwrap_or_default()
}

pub(crate) fn save(p: &Preferences) -> anyhow::Result<()> {
    use std::io::Write;
    let root = crate::store::Store::settings_dir();
    fdl_core::vfs::create_dir_all(&root)?;
    let tmp = root.join("preferences.json.tmp");
    let mut f = fdl_core::vfs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(p)?)?;
    f.sync_all()?;
    fdl_core::vfs::rename(tmp, path())?;
    *STAMP.lock().unwrap() = stamp();
    apply(p.clone());
    Ok(())
}

static STAMP: std::sync::Mutex<Option<std::time::SystemTime>> = std::sync::Mutex::new(None);
fn stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

fn for_each_editor(this: &mut Workspace, cx: &mut Context<Workspace>, f: impl Fn(&mut crate::editor::view::Editor, &mut Context<crate::editor::view::Editor>) + Copy) {
    for ed in this.all_editors() { ed.update(cx, |e, cx| f(e, cx)); }
    for peer in Workspace::other_workspaces(cx) {
        peer.update(cx, |ws, cx| for ed in ws.all_editors() { ed.update(cx, |e, cx| f(e, cx)); });
    }
}

pub(crate) fn apply_reloaded(this: &mut Workspace, old: &Preferences, cx: &mut Context<Workspace>) {
    let p = prefs();
    if p.appearance != old.appearance { apply_appearance(&p.appearance); sync_dark(cx); }
    if (p.effective_glass_opacity() - old.effective_glass_opacity()).abs() > 1e-4 || p.glass_whole_app != old.glass_whole_app || p.workbench_atmosphere != old.workbench_atmosphere {
        cx.defer(|cx| {
            for w in cx.windows() {
                if let Some(h) = w.downcast::<Workspace>() {
                    let _ = h.update(cx, |_, win, _| win.set_background_appearance(theme::window_background_for_fs(win.is_fullscreen())));
                }
            }
            cx.refresh_windows();
        });
    }
    if p.emoji_style != old.emoji_style { crate::emoji_style::apply(cx); themes::touch(); }
    if p.close_to_tray != old.close_to_tray { crate::tray::sync(); }
    if p.sync_proxy != old.sync_proxy { fdl_core::remote::proxy::set_override(Some(p.sync_proxy.clone())); }
    if p.local_backup_dir != old.local_backup_dir || p.local_backup_interval_hours != old.local_backup_interval_hours { crate::local_backup::reschedule(cx); }
    if (p.vim, p.vim_ime) != (old.vim, old.vim_ime) { for_each_editor(this, cx, |e, cx| e.vim_pref_changed(cx)); }
    if (p.spell_check, p.grammar_check, &p.spell_lang) != (old.spell_check, old.grammar_check, &old.spell_lang) { crate::spelling::bump(); }
    if p.typewriter != old.typewriter { for_each_editor(this, cx, |e, cx| e.typewriter_changed(cx)); }
    if old.auto_update && !p.auto_update { crate::update::on_auto_update_disabled(cx); }
    if !old.auto_update && p.auto_update { crate::update::on_auto_update_enabled(cx); }
    if p.outline_mode != old.outline_mode || (p.outline_mode.is_empty() && p.outline_open != old.outline_open) {
        let pinned = outline_initial_pinned_of(&p);
        for_each_editor(this, cx, |e, cx| if !e.board_file && !e.table_file && !e.embedded { e.cat_pinned = pinned; e.cat_float = false; cx.notify(); });
    }
    refresh_all(this, cx);
}

pub(crate) fn reread(this: &mut Workspace, cx: &mut Context<Workspace>) {
    crate::autostart::refresh();
    let now = stamp();
    if now.is_none() || *STAMP.lock().unwrap() == now { return }
    let old = prefs();
    load();
    apply_reloaded(this, &old, cx);
}

pub(crate) fn refresh_all(this: &mut Workspace, cx: &mut Context<Workspace>) {
    fn refresh(ws: &mut Workspace, cx: &mut Context<Workspace>) {
        for editor in ws.all_editors() {
            editor.update(cx, |e, cx| {
                e.cache.borrow_mut().clear();
                e.refresh_theme();
                if let Some(b) = e.board_view() { b.update(cx, |b, cx| b.refresh_chrome(cx)); }
                cx.notify();
            });
        }
        cx.notify();
    }
    refresh(this, cx);
    for peer in Workspace::other_workspaces(cx) {
        peer.update(cx, refresh);
    }
    crate::app::set_menus(cx);
    cx.refresh_windows();
}

pub(crate) fn watch_themes(cx: &mut Context<Workspace>) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.swap(true, std::sync::atomic::Ordering::Relaxed) { return }
    let mut last = themes::stamp();
    let mut watch = crate::disk_watch::Watch::default();
    cx.spawn(async move |_, cx| loop {
        let mut targets = vec![];
        for dir in std::iter::once(themes::dir()).chain(themes::legacy_dir()) {
            let target = if dir.exists() { Some(dir) } else { dir.parent().map(|p| p.to_path_buf()) };
            if let Some(path) = target { targets.push(crate::disk_watch::Target { path, deep: false }); }
        }
        watch.follow(targets);
        watch.wait((!watch.covers()).then_some(std::time::Duration::from_millis(800)), cx.background_executor()).await;
        let now = cx.background_executor().spawn(async { themes::stamp() }).await;
        if now == last { continue }
        last = now;
        cx.update(|cx| for w in cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()) { let _ = w.update(cx, |w, _, cx| w.reload_themes(cx)); });
    }).detach();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page { #[default] General, Appearance, Editing, Shortcuts, Sync, Privacy, Agents, About }

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::General => tr("通用", "General"),
            Page::Appearance => tr("外观", "Appearance"),
            Page::Editing => tr("编辑", "Editing"),
            Page::Shortcuts => tr("快捷键", "Shortcuts"),
            Page::Sync => tr("同步与备份", "Sync & Backup"),
            Page::Privacy => tr("网络与隐私", "Network & Privacy"),
            Page::Agents => tr("Agent", "Agent"),
            Page::About => tr("关于", "About"),
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Page::General => "view-settings",
            Page::Appearance => "palette",
            Page::Editing => "pen-line",
            Page::Shortcuts => "keyboard",
            Page::Sync => "cloud",
            Page::Privacy => "lock",
            Page::Agents => "code",
            Page::About => "info",
        }
    }
}

const NAV: [Option<Page>; 9] = [Some(Page::General), Some(Page::Appearance), Some(Page::Editing), Some(Page::Agents), Some(Page::Shortcuts), Some(Page::Sync), Some(Page::Privacy), None, Some(Page::About)];

const COLUMN_W: f32 = 640.;

pub(crate) fn group(id: impl Into<ElementId>, title: Option<&'static str>, rows: Vec<AnyElement>) -> Div {
    let n = rows.len();
    let mut card = Card::new(id).w_full().overflow_hidden();
    for (i, r) in rows.into_iter().enumerate() {
        card = card.child(div().w_full().flex().flex_col().child(r));
        if i + 1 < n { card = card.child(Separator::new()); }
    }
    div().w_full().flex().flex_col().gap(px(crate::design::geo().label_gap)).children(title.map(caption)).child(card)
}

pub(crate) fn card_edges<E: Styled>(e: E, first: bool, last: bool) -> E {
    let r = px(crate::design::geo().card_r);
    let e = if first { e.rounded_t(r) } else { e };
    if last { e.rounded_b(r) } else { e }
}

pub(crate) fn settings_primary_px() -> f32 { theme::ui_font() }
pub(crate) fn settings_secondary_px() -> f32 { theme::ui_font_small() }
pub(crate) fn settings_section_px() -> f32 { theme::ui_font_small() }
pub(crate) fn settings_primary_lh() -> f32 { (settings_primary_px() * 1.46).round() }
pub(crate) fn settings_secondary_lh() -> f32 { settings_secondary_px() + 6. }
pub(crate) fn settings_section_lh() -> f32 { settings_section_px() + 4. }

pub(crate) fn caption(t: &'static str) -> Div {
    div().px(px(4.)).text_size(px(settings_section_px())).line_height(px(settings_section_lh())).font_weight(FontWeight::SEMIBOLD).text_color(Theme::sidebar_section()).child(t)
}

pub(crate) fn row(title: impl Into<SharedString>, desc: Option<SharedString>, control: impl IntoElement) -> Div {
    div().w_full().child(crate::design::Item::new(title).description(desc).child(control))
}

fn desc(s: &'static str) -> Option<SharedString> { Some(s.into()) }

pub(crate) fn switch(id: impl Into<ElementId>, on: bool) -> crate::design::focus::Focusable {
    let id = id.into();
    crate::design::focus::focusable(div().id(id.clone()).flex_none().flex().items_center().cursor_control().child(Switch::new(on).keyed(id)), 10.)
}

fn note_folder_badge_colors(meta: &fdl_core::top_folders::SpaceMeta, missing: bool, dark: bool) -> (Hsla, Hsla, Hsla) {
    if missing {
        let fg = color::destructive();
        return (color::destructive_soft(), fg, crate::design::alpha(fg, if dark { 0.35 } else { 0.22 }));
    }
    if crate::themes::space_theme::is_tinted(meta.space_color.as_deref(), meta.space_intensity) {
        let theme = crate::themes::space_theme::theme_for(meta.space_color.as_deref(), meta.space_intensity);
        let forced = if dark { crate::themes::space_theme::SpaceAppearance::Dark } else { crate::themes::space_theme::SpaceAppearance::Light };
        let look = crate::themes::space_theme::resolve(&theme.with_appearance(forced), dark, theme::glass_opacity());
        return (look.badge_bg, look.badge_fg, crate::design::alpha(look.badge_fg, if dark { 0.22 } else { 0.18 }));
    }
    let bg = if dark { color::accent() } else { color::muted() };
    (bg, color::secondary_foreground(), color::border())
}

pub struct PrefMenu {
    id: SharedString,
    labels: Vec<SharedString>,
    actions: Option<Option<usize>>,
    selected: usize,
    focused: usize,
    on: std::rc::Rc<dyn Fn(&mut Workspace, usize, &mut Context<Workspace>)>,
}

impl PrefMenu {
    pub(crate) fn actions(id: SharedString, labels: Vec<SharedString>, danger: Option<usize>, on: std::rc::Rc<dyn Fn(&mut Workspace, usize, &mut Context<Workspace>)>) -> Self {
        PrefMenu { id, labels, actions: Some(danger), selected: usize::MAX, focused: 0, on }
    }
    pub(crate) fn id(&self) -> &SharedString { &self.id }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FontTarget { Doc, Code, Ui }

impl FontTarget {
    fn key(self) -> &'static str { match self { FontTarget::Doc => "doc", FontTarget::Code => "code", FontTarget::Ui => "ui" } }
    fn current(self) -> String { let p = prefs(); match self { FontTarget::Doc => p.doc_family, FontTarget::Code => p.code_family, FontTarget::Ui => p.ui_family } }
    fn recent(self, p: &Preferences) -> &Vec<String> { match self { FontTarget::Doc => &p.recent_doc_fonts, FontTarget::Code => &p.recent_code_fonts, FontTarget::Ui => &p.recent_ui_fonts } }
    fn reset_label(self) -> &'static str {
        match self { FontTarget::Doc | FontTarget::Code => tr("跟随主题", "Theme default"), FontTarget::Ui => tr("跟随系统字体", "System font") }
    }
    fn show(self, family: &str) {
        match self { FontTarget::Doc => themes::set_doc_font(family), FontTarget::Code => themes::set_code_font(family), FontTarget::Ui => theme::set_ui_family(family) }
    }
}

pub struct FontMenu {
    pub field: Entity<TextField>,
    target: FontTarget,
    focused: Option<usize>,
    others: bool,
    previewing: Option<String>,
    preview_task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _sub: Subscription,
}

#[derive(Clone, Debug, PartialEq)]
enum Choice {
    Reset,
    Header(SharedString),
    Font { family: String, dl: Option<&'static str>, flat: bool },
    Others(usize, bool),
}

impl Choice {
    fn key(&self) -> Option<String> {
        match self {
            Choice::Reset => Some(String::new()),
            Choice::Font { dl: Some(id), .. } => Some(format!("{DOWNLOAD}{id}")),
            Choice::Font { family, .. } => Some(family.clone()),
            _ => None,
        }
    }
}

const DOWNLOAD: char = '\u{1}';

fn key_family(key: &str, cx: &App) -> Option<String> {
    let Some(id) = key.strip_prefix(DOWNLOAD) else { return Some(key.to_string()) };
    let e = crate::font_downloads::entry(id)?;
    (crate::font_downloads::fonts(id).is_some() || crate::fonts::installed(&e.family, cx)).then(|| e.family.clone())
}

fn class_order(lang: Lang) -> [crate::font_classes::Class; 8] {
    use crate::font_classes::Class::*;
    if matches!(lang, Lang::Zh | Lang::ZhTw | Lang::Ja | Lang::Ko) { [Hei, Song, Kai, Yuan, Mono, LatinSans, LatinSerif, Other] } else { [LatinSans, LatinSerif, Mono, Hei, Song, Kai, Yuan, Other] }
}

fn font_info(family: &str, dl: Option<&crate::font_downloads::Entry>) -> crate::font_classes::Info {
    use crate::font_classes::{guess, info, Class, Info};
    if let Some(e) = dl {
        let cjk = e.group == crate::font_downloads::Group::Cjk || e.id == "maple-mono-cn";
        let han = if cjk { 1. } else { 0. };
        return Info { class: e.class(), latin: true, han, trad: cjk, kana: false, hangul: false, arabic: false, symbol: false, other_lang: false };
    }
    let mut i = info(family).unwrap_or_else(|| guess(family));
    if let Some(c) = crate::font_classes::known(family) { i.class = c; }
    if i.class == Class::Other && i.latin && !i.symbol { i.class = Class::LatinSans; }
    i
}

fn folded(i: &crate::font_classes::Info, lang: Lang) -> bool {
    let own = match lang { Lang::Ar => i.arabic, Lang::Ko => i.hangul, Lang::Ja => i.kana, _ => false };
    i.symbol || i.other_lang && !own
}

fn rank(i: &crate::font_classes::Info, lang: Lang) -> u8 {
    match lang {
        Lang::Zh => if i.simplified() { 0 } else if i.han > 0.2 { 1 } else { 2 },
        Lang::ZhTw => if i.trad { 0 } else { 1 },
        Lang::Ja => if i.kana { 0 } else { 1 },
        Lang::Ko => if i.hangul { 0 } else { 1 },
        _ => if i.latin { 0 } else { 1 },
    }
}

fn font_choices(term: &str, target: FontTarget, others: bool, cx: &App) -> Vec<Choice> {
    let downloads: Vec<&'static crate::font_downloads::Entry> = if target == FontTarget::Doc { crate::font_downloads::listed().collect() } else { vec![] };
    let p = prefs();
    arrange(term, others, &crate::fonts::families(cx), &downloads, &p.font_favorites, target.recent(&p), lang(), target == FontTarget::Code)
}

fn arrange(term: &str, others: bool, families: &[String], downloads: &[&'static crate::font_downloads::Entry], favorites: &[String], recent: &[String], lang: Lang, mono_first: bool) -> Vec<Choice> {
    use crate::font_downloads as fd;
    let mut all: Vec<(String, Option<&'static fd::Entry>)> = families.iter().filter(|f| !downloads.iter().any(|d| d.family.eq_ignore_ascii_case(f))).map(|f| (f.clone(), None)).collect();
    all.extend(downloads.iter().map(|d| (d.family.clone(), Some(*d))));
    let name = |f: &str, d: Option<&fd::Entry>| d.map_or_else(|| f.to_string(), |d| d.name().to_string());
    let font = |f: &str, d: Option<&'static fd::Entry>, flat: bool| Choice::Font { family: f.to_string(), dl: d.map(|d| d.id.as_str()), flat };
    let mut order = class_order(lang);
    if mono_first && let Some(i) = order.iter().position(|c| *c == crate::font_classes::Class::Mono) { order[..=i].rotate_right(1); }
    let sort_key = |(f, d): &(String, Option<&'static fd::Entry>)| { let i = font_info(f, *d); (order.iter().position(|c| *c == i.class), rank(&i, lang), d.is_some(), crate::font_classes::known_rank(f), name(f, *d).to_lowercase()) };
    let term = term.trim().to_lowercase();
    if !term.is_empty() {
        let mut hits: Vec<_> = all.into_iter().filter(|(f, d)| f.to_lowercase().contains(&term) || fdl_core::spell::matches(f, &term) || d.is_some_and(|d| d.zh.to_lowercase().contains(&term) || fdl_core::spell::matches(&d.zh, &term) || d.en.to_lowercase().contains(&term))).collect();
        hits.sort_by_cached_key(sort_key);
        return hits.iter().map(|(f, d)| font(f, *d, true)).collect();
    }
    let find = |f: &String| all.iter().find(|(a, _)| a.eq_ignore_ascii_case(f)).cloned();
    let mut list = vec![Choice::Reset];
    for (label, picks) in [(tr("收藏", "Favorites"), favorites), (tr("最近使用", "Recent"), recent)] {
        let rows: Vec<_> = picks.iter().filter_map(find).take(5).collect();
        if rows.is_empty() { continue }
        list.push(Choice::Header(label.into()));
        list.extend(rows.iter().map(|(f, d)| font(f, *d, true)));
    }
    let (mut shown, mut hidden): (Vec<_>, Vec<_>) = all.into_iter().partition(|(f, d)| !folded(&font_info(f, *d), lang));
    shown.sort_by_cached_key(sort_key);
    hidden.sort_by_cached_key(|(f, _)| f.to_lowercase());
    let mut class = None;
    for (f, d) in &shown {
        let c = font_info(f, *d).class;
        if class != Some(c) { list.push(Choice::Header(c.label().into())); class = Some(c); }
        list.push(font(f, *d, false));
    }
    if !hidden.is_empty() {
        list.push(Choice::Others(hidden.len(), others));
        if others { list.extend(hidden.iter().map(|(f, d)| font(f, *d, true))); }
    }
    list
}

fn font_sample() -> &'static str {
    match lang() {
        Lang::Zh | Lang::ZhTw => "永和九年 The quick brown fox",
        Lang::Ja => "いろはにほへと The quick brown fox",
        Lang::Ko => "다람쥐 헌 쳇바퀴 The quick brown fox",
        Lang::Ar => "أبجد هوز The quick brown fox",
        _ => "The quick brown fox jumps",
    }
}

fn font_row(family: &str, dl: Option<&'static str>, flat: bool, g: SharedString, focused: bool, current: &str, (key, row, target): (String, usize, FontTarget), cx: &mut Context<Workspace>) -> Div {
    use crate::font_downloads as fd;
    let e = dl.and_then(fd::entry);
    let zh = matches!(lang(), Lang::Zh | Lang::ZhTw);
    let info = font_info(family, e);
    let small = |t: String| div().flex_none().text_size(px(crate::design::geo().text_xs)).text_color(crate::design::color::muted_foreground()).child(t);
    let tag = |t: &str| crate::design::Badge::new(t.to_string());
    let here = e.is_none_or(|e| fd::on_disk(&e.id) || crate::fonts::installed(&e.family, cx) && !fd::registered(&e.id));
    let drawable = e.is_none_or(|e| crate::fonts::installed(&e.family, cx) || fd::fonts(&e.id).is_some() && fd::register(&e.id, cx.text_system()));
    let mut tags: Vec<&str> = vec![];
    if zh && !info.class.cjk() && info.han < 0.2 && !folded(&info, lang()) && (flat || info.class == crate::font_classes::Class::Mono) { tags.push(tr("西文", "Latin")); }
    if lang() == Lang::Zh && info.partial_han() { tags.push(if info.trad { tr("繁体为主", "Traditional") } else { tr("部分中文", "Partial Chinese") }); }
    if e.is_some_and(|e| e.trial) { tags.push(tr("试用", "Trial")); }
    let picked = family.eq_ignore_ascii_case(current);
    let status = match e {
        Some(e) if fd::pending(&e.id) => small(format!("{:.0}%", fd::progress(&e.id) * 100.)).into_any_element(),
        Some(e) if !here => {
            let mb = e.size() as f64 / 1e6;
            div().flex_none().flex().items_center().gap(px(4.)).child(small(if mb < 10. { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }))
                .child(crate::design::icon("download", 14., crate::design::color::muted_foreground())).into_any_element()
        }
        _ => div().flex_none().w(px(16.)).flex().justify_center().when(picked, |d| d.child(crate::design::icon("check", 14., crate::design::color::foreground()))).into_any_element(),
    };
    let fav = prefs().font_favorites.iter().any(|f| f.eq_ignore_ascii_case(family));
    let label: SharedString = e.map_or_else(|| family.to_string(), |e| e.name().to_string()).into();
    let sample = if drawable { div().font_family(SharedString::from(family.to_string())).text_color(crate::design::color::muted_foreground()).child(font_sample()) }
        else { div().text_color(crate::design::color::disabled()).child(tr("下载后可预览", "Preview after download")) };
    let (del, star) = (dl.map(str::to_string), family.to_string());
    let hover_key = key.clone();
    div().w_full().flex().flex_col().relative().children(crate::devtools::row_probe(label.clone())).child(MenuItem::new(g.clone()).selected(focused)
        .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered { w.preview_font(hover_key.clone(), row, cx) }))
        .on_click(cx.listener(move |w, _, window, cx| w.pick_font(key.clone(), target, window, cx)))
        .child(div().flex_none().w(px(150.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui::ui_text(label)))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_size(px(theme::ui_font())).child(sample))
        .children(tags.into_iter().map(tag))
        .child(status)
        .when(e.is_some_and(|e| fd::on_disk(&e.id) && !fd::pending(&e.id)), |d| d.child(div().relative().children(crate::devtools::anchor_probe(format!("font-del-{}", del.clone().unwrap_or_default())))
            .child(Button::ghost(SharedString::from(format!("font-del-{}", del.clone().unwrap_or_default()))).sized(ButtonSize::Xs).icon("bin")
            .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if let Some(id) = &del { w.delete_download(id, cx) } })))))
        .child(Button::ghost(SharedString::from(format!("{g}-star"))).sized(ButtonSize::Xs)
            .child(crate::design::icon("star", 14., if fav { crate::design::color::primary() } else { crate::design::color::disabled() }))
            .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.toggle_favorite(&star, cx) }))))
}

thread_local! {
    static DOC_CUSTOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DOC_SIZE_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static LINE_CUSTOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static GAP_CUSTOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn segmented(id: &'static str, labels: &[&'static str], selected: usize, on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + Clone + 'static, cx: &mut Context<Workspace>) -> Segmented {
    Segmented::new().named(id).children(labels.iter().enumerate().map(|(i, label)| {
        let on = on.clone();
        Segment::new((id, i), *label).selected(i == selected).on_click(cx.listener(move |w, _, _, cx| on(w, i, cx)))
    }))
}

pub(crate) fn keycap(id: impl Into<ElementId>, key: &str, recording: bool) -> Field { keys_field(id, key, recording, tr("按下新的组合键…", "Press keys…")) }

pub(crate) fn keys_field(id: impl Into<ElementId>, key: &str, recording: bool, waiting: &'static str) -> Field {
    let muted = |t: &str| div().text_color(crate::design::color::muted_foreground()).child(t.to_string()).into_any_element();
    let body = if key.is_empty() { muted(if recording { waiting } else { tr("未设置", "Not set") }) } else { crate::design::KbdGroup::new(crate::shortcuts::strokes(key)).into_any_element() };
    Field::new(id).sized(FieldSize::Sm).focused(recording).min_w(px(144.)).justify_center().cursor_control().child(body)
}

pub(crate) fn link_button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::ghost(id).label(label)
}

pub(crate) fn button(id: impl Into<ElementId>, label: &'static str) -> Button {
    Button::outline(id).sized(ButtonSize::Sm).label(label)
}

const PAGE_S: f32 = 0.9;
const SAMPLE_RADIUS: f32 = crate::design::G.card_r;

fn sample_page(t: &themes::Theme, s: f32) -> Div {
    let st = t.style;
    let sc = |v: f32| px((v * s).max(0.5));
    let text = st.color("page.color").unwrap_or_else(|| st.token("text"));
    let dl = |n: f32| themes::doc_len_in(st, n);
    let body = dl(st.num("page.size"));
    let line = themes::body_line_for(body, dl(st.num("page.line")));
    let (font, mono): (SharedString, SharedString) = (themes::doc_font_in(st, "page.font").into(), themes::doc_font_in(st, "pre.font").into());
    let g0 = st.num("p.gap");
    let gap = if g0 > 0. { sc(g0).clamp(px(4.), px(9.)) * (themes::block_gap_for(g0, body) / g0) } else { sc(themes::block_gap_for(g0, body)) };
    let p = |c: Div| c.text_size(sc(body)).line_height(sc(line));
    let heading = |l: u8, s: &'static str| {
        let h = format!("h{l}");
        div().text_size(sc(dl(st.num(&format!("{h}.size"))))).line_height(sc(dl(st.num(&format!("{h}.line"))))).font_weight(FontWeight(st.num(&format!("{h}.weight"))))
            .text_color(st.color(&format!("{h}.color")).unwrap_or(text)).child(s)
    };
    let link = st.color("a.color").unwrap_or(text);
    let chip = |s: &'static str| div().px(sc(st.num("code.pad")).max(px(2.))).rounded(sc(st.num("code.radius"))).bg(st.color("code.bg").unwrap_or_else(|| st.token("code_chip")))
        .border_1().border_color(st.color("code.border").unwrap_or_else(|| st.token("code_chip_border"))).font_family(mono.clone()).text_color(st.color("code.color").unwrap_or(text)).child(s);
    let para = p(div().flex().flex_wrap().items_center())
        .child(tr("Oh My Notes 是一款", "Oh My Notes is a "))
        .child(div().font_weight(FontWeight(st.num("strong.weight"))).text_color(st.color("strong.color").unwrap_or(text)).child(tr("安静的本地笔记应用", "fast, local-first notes app")))
        .child(tr("，", ", "))
        .child(tr("文档就是电脑上的文件。", "your notes are files. "))
        .child(tr("输入 ", "Type "))
        .child(chip("/"))
        .child(tr(" 插入内容，", " to insert, "))
        .child(tr("详见", "see "))
        .child(div().flex().child(div().text_color(link).when(st.flag("a.underline"), |d| d.underline()).child(tr("写作基础", "Writing basics"))).child(tr("。", ".")));
    let strong_c = st.color("strong.color").unwrap_or(text);
    let prose = |t: &'static str, strong: &'static str, em: &'static str| {
        let mut marks = vec![];
        if let Some(i) = t.find(strong).filter(|_| !strong.is_empty()) { marks.push((i..i + strong.len(), HighlightStyle { font_weight: Some(FontWeight(st.num("strong.weight"))), color: Some(strong_c), ..Default::default() })); }
        if let Some(i) = t.find(em).filter(|_| !em.is_empty()) { marks.push((i..i + em.len(), HighlightStyle { font_style: Some(FontStyle::Italic), ..Default::default() })); }
        marks.sort_by_key(|m| m.0.start);
        p(div()).child(StyledText::new(t).with_highlights(marks))
    };
    let long = prose(tr("好的阅读字体让长文不累眼：字距匀称，标点端正，笔画在小字号下依然清楚。正文用文档字体排版，标题跟着一起变；代码块仍然用主题的等宽字体，不受影响。写得久了你会发现，安静的页面最适合思考，也最适合把一件事慢慢想清楚。",
        "A good reading face keeps long text easy on the eyes: even spacing, upright punctuation, strokes that stay clear at small sizes. Body text uses the document font and headings follow; code blocks keep the theme's monospace face. Write for a while and you'll find a quiet page is the best place to think a thing through."),
        tr("文档字体", "document font"), tr("代码块仍然用主题的等宽字体", "code blocks keep the theme's monospace face"));
    let mixed = prose(tr("笔记存成 Markdown（.md）和 DocxXML 文件，同步交给 iCloud、Git 或 Syncthing。中文与 English 混排时，引号写作“这样”，书名写作《瓦尔登湖》（Walden, 1854），数字 0123456789 也排得整齐。",
        "Notes are stored as Markdown (.md) and DocxXML files; syncing is left to iCloud, Git or Syncthing. Mixed text keeps its own punctuation — “quotes”, (parentheses), Walden (1854) — and the figures 0123456789 line up."),
        "", tr("Walden, 1854", "Walden"));
    let indent = sc(st.num("list.indent")).max(px(10.));
    let marker = |m: Div| div().flex_none().w(indent).flex().justify_center().child(m);
    let bullet_c = st.color("bullet.color").unwrap_or(text);
    let bullet = |s: &'static str| div().flex().items_center().child(marker(div().size(sc(6.).max(px(3.))).rounded_full().bg(bullet_c))).child(p(div()).child(s));
    let num_c = st.color("number.color").unwrap_or(text);
    let number = |n: &'static str, s: &'static str| div().flex().items_center().child(marker(p(div()).text_color(num_c).child(n))).child(p(div()).child(s));
    let task_size = st.num("task.size");
    let task = |done: bool, label: SharedString| div().flex().items_center().child(marker(
            div().size(sc(task_size)).rounded(sc(st.num("task.radius"))).flex().items_center().justify_center()
                .when(done, |d| d.bg(st.color("task.checked").unwrap_or_else(|| st.token("primary")))
                    .child(ui::icon("todo-check", (task_size * s * 0.75).round(), st.color("task.check").unwrap_or_else(gpui::white))))
                .when(!done, |d| d.border_1().border_color(st.color("task.border").unwrap_or_else(|| st.token("todo_box"))))))
        .child(p(div()).child(label).when(done, |d| d.text_color(st.color("done.color").unwrap_or_else(|| st.token("todo_done"))).when(st.flag("done.strike"), |d| d.line_through())));
    let quote = div().flex().gap(sc((st.num("quote.indent") - st.num("quote.bar")).max(4.)))
        .child(div().flex_none().w(sc(st.num("quote.bar")).max(px(1.))).rounded(px(1.)).bg(st.color("quote.bar-color").unwrap_or_else(|| st.token("quote_bar"))))
        .child(p(div()).text_color(st.color("quote.color").unwrap_or(text)).when(st.flag("quote.italic"), |d| d.italic()).child(tr("每一篇指南都是用 Oh My Notes 写成的，放心修改。", "Every guide is written in Oh My Notes. Edit them freely.")));
    let callout = div().px(sc(st.num("callout.pad-x"))).py(sc(st.num("callout.pad-y"))).rounded(sc(st.num("callout.radius")))
        .bg(st.named("callout", "light-yellow").unwrap_or_else(|| st.token("code_chip")))
        .when(st.num("callout.border") > 0., |d| d.border(sc(st.num("callout.border")).max(px(1.))).border_color(st.named("border", "yellow").unwrap_or_else(|| st.token("code_chip_border"))))
        .child(p(div().flex().gap(px(6.))).child("💡").child(tr("一边读一边动手试，记得最快。", "Try things as you read; it sticks faster.")));
    let line_c = st.color("table.line").unwrap_or_else(|| st.token("table_line"));
    let cell = |s: &'static str, head: bool| div().flex_1().px(px(6.)).py(px(3.)).when(head, |d| d.bg(st.color("th.bg").unwrap_or_else(|| st.token("table_header"))).font_weight(FontWeight::SEMIBOLD)).child(s);
    let row = |a: &'static str, b: &'static str, head: bool, last: bool| div().flex().when(!last, |d| d.border_b_1().border_color(line_c))
        .child(cell(a, head).border_r_1().border_color(line_c)).child(cell(b, head));
    let table = div().w_full().rounded(sc(st.num("table.radius"))).border_1().border_color(line_c).overflow_hidden()
        .text_size(sc(dl(st.num("table.size")))).line_height(sc(dl(st.num("table.line-height"))))
        .child(row(tr("按键", "Keys"), tr("作用", "Does"), true, false)).child(row(crate::shortcuts::hint("workspace::NewDoc", "⌘ N"), tr("新建文档", "New document"), false, false)).child(row(crate::shortcuts::keys("⌘ J"), tr("搜索所有文档", "Search documents"), false, true));
    let (hr_c, hr_w) = (st.color("hr.color").unwrap_or_else(|| st.token("separator_dots")), (st.num("hr.width") * s).max(0.6));
    let hr_style = st.line("hr.style");
    let hr = canvas(|_, _, _| {}, move |b, _, window, _| {
        let (step, dash) = match hr_style { themes::LineStyle::Solid => return window.paint_quad(fill(Bounds::new(b.origin, size(b.size.width, px(hr_w))), hr_c)), themes::LineStyle::Dashed => (8., 4.), themes::LineStyle::Dotted => (hr_w + 2.5, hr_w) };
        let mut x = 0.;
        while x + dash <= f32::from(b.size.width) {
            window.paint_quad(fill(Bounds::new(point(b.origin.x + px(x), b.origin.y), size(px(dash), px(hr_w))), hr_c).corner_radii(px(if hr_style == themes::LineStyle::Dotted { hr_w / 2. } else { 0. })));
            x += step;
        }
    }).w_full().h(px(hr_w));
    let syn = |k: &str| st.color(&format!("syntax.{k}")).unwrap_or(text);
    let tok = |s: &'static str, c: Hsla| div().text_color(c).child(s);
    let code_line = |n: &'static str, parts: Vec<Div>| div().flex()
        .when(st.flag("pre.numbers"), |d| d.child(div().flex_none().w(px(16.)).mr(px(8.)).text_color(st.color("pre.number-color").unwrap_or_else(|| st.token("code_line_number"))).child(n)))
        .children(parts);
    let code = div().w_full().overflow_hidden().px(px(10.)).py(px(7.)).rounded(sc(st.num("pre.radius"))).bg(st.color("pre.bg").unwrap_or_else(|| st.token("code_bg")))
        .border_1().border_color(st.color("pre.border").unwrap_or_else(|| st.token("code_border")))
        .font_family(mono.clone()).text_size(sc(dl(st.num("pre.size")))).line_height(sc(dl(st.num("pre.line")))).text_color(st.color("pre.color").unwrap_or_else(|| st.token("code_text")))
        .child(code_line("1", vec![tok("# ", syn("comment")), tok(tr("备份文档库", "back up your documents"), syn("comment"))]))
        .child(code_line("2", vec![tok("cd ", syn("function")), tok("~/Documents ", text), tok("&& ", syn("keyword")), tok("tar ", syn("function")), tok("-czf ", syn("attr")), tok("\"Oh My Notes.tar.gz\" ", syn("string")), tok("\"Oh My Notes\"", syn("string"))]))
        .child(code_line("3", vec![tok("echo ", syn("function")), tok("\"done\"", syn("string"))]));
    let paper = st.color("page.bg").unwrap_or_else(|| st.token("bg_body"));
    let fade = div().absolute().left_0().right_0().bottom_0().h(px(56.)).rounded_b(px(SAMPLE_RADIUS)).bg(linear_gradient(180., linear_color_stop(paper.opacity(0.), 0.), linear_color_stop(paper, 1.)));
    div().relative().size_full().flex().justify_center().items_start().bg(paper).rounded_b(px(SAMPLE_RADIUS)).font_family(font).text_color(text).overflow_hidden()
        .child(div().w_full().min_w_0().overflow_hidden().max_w((sc(st.num("page.width")) * 1.5).min(px(880.))).px(px(40.)).pt(px(28.)).flex().flex_col().gap(gap)
            .child(div().text_size(sc(dl(st.num("title.size")))).line_height(sc(dl(st.num("title.size")) * 1.25)).font_weight(FontWeight(st.num("title.weight")))
                .font_family(SharedString::from(themes::doc_font_in(st, "title.font"))).text_color(st.color("title.color").unwrap_or(text)).child(tr("开始指南", "Getting started")))
            .child(para)
            .child(long)
            .child(callout)
            .child(heading(1, tr("五分钟上手", "Five minutes")))
            .child(div().flex().flex_col().child(task(true, tr("打开这份指南", "Open this guide").into())).child(task(false, crate::shortcuts::keys(tr("按 ⌘ N 新建一篇文档", "Press ⌘ N for a new document")).replace(crate::shortcuts::keys("⌘ N"), crate::shortcuts::hint("workspace::NewDoc", "⌘ N")).into())))
            .child(heading(2, tr("三种输入方式", "Three ways to write")))
            .child(div().flex().flex_col().child(bullet(tr("斜杠菜单：输入 / 插入任意内容块", "Slash menu: type / to insert any block"))).child(bullet(tr("Markdown：# 加空格变标题", "Markdown: # and a space make a heading"))))
            .child(div().flex().flex_col().child(number("1.", tr("先读「写作基础」", "Read Writing basics first"))).child(number("2.", tr("再看「内容块」", "Then Content blocks"))))
            .child(quote)
            .child(heading(2, tr("中英混排", "Mixed scripts")))
            .child(mixed)
            .child(heading(3, tr("最常用的快捷键", "Shortcuts to know")))
            .child(table)
            .child(div().w_full().py(px(2.)).child(hr))
            .child(code))
        .child(fade)
}

fn badge(t: &themes::Theme) -> Option<&'static str> {
    if t.customized() { Some(tr("已修改", "Edited")) } else if t.bundled.is_none() { Some(tr("自定义", "Custom")) } else { None }
}

fn popup_button(id: impl Into<ElementId>, label: impl Into<SharedString>, open: bool) -> Field {
    Field::select(id).sized(FieldSize::Sm).max_w(px(220.)).open(open).child(div().min_w_0().truncate().child(ui::ui_text(label.into())))
}

fn apply_theme(w: &mut Workspace, id: String, cx: &mut Context<Workspace>) {
    let feishu = themes::themes().iter().find(|t| t.id == id).is_some_and(|t| t.style.feishu);
    w.theme_menu = None;
    w.set_pref(move |p| { p.theme = id; p.feishu = feishu; }, cx)
}

pub struct VaultSwitchDialog {
    pub prompt: crate::local_folders::SwitchPrompt,
    pub mode: fdl_core::vault::SwitchMode,
    pub big_confirm: bool,
}

pub(crate) fn format_dir_display(root: &std::path::Path) -> String {
    if cfg!(target_os = "windows") {
        root.display().to_string()
    } else {
        dirs::home_dir().and_then(|h| root.strip_prefix(h).ok().map(|r| format!("~/{}", r.display()))).unwrap_or_else(|| root.display().to_string())
    }
}

fn glass_mode_label(v: f32) -> &'static str {
    if v <= 0.01 { tr("通透", "Clear") }
    else if v >= 0.999 { tr("实色", "Solid") }
    else if v < 0.40 { tr("轻透", "Light") }
    else if v < 0.75 { tr("柔和", "Balanced") }
    else { tr("深邃", "Deep") }
}

fn paper_preset_label(preset: themes::PaperPreset) -> &'static str {
    match lang() {
        Lang::Zh | Lang::En => preset.label(english()),
        l => crate::l10n::get(l, preset.label(false)).unwrap_or_else(|| preset.label(true)),
    }
}

fn workbench_atmosphere_label(atmo: themes::WorkbenchAtmosphere) -> &'static str {
    match lang() {
        Lang::Zh | Lang::En => atmo.label(english()),
        l => crate::l10n::get(l, atmo.label(false)).unwrap_or_else(|| atmo.label(true)),
    }
}

pub(crate) fn sync_drive_label(path: &std::path::Path) -> Option<&'static str> {
    match fdl_core::store::sync_drive(path)?.as_str() {
        "icloud" => Some("iCloud"),
        "onedrive" => Some("OneDrive"),
        "dropbox" => Some("Dropbox"),
        "google" => Some("Google Drive"),
        "nutstore" => Some(tr("坚果云", "Nutstore")),
        "baidu" => Some(tr("百度网盘", "Baidu Netdisk")),
        "box" => Some("Box"),
        _ => None,
    }
}

impl Workspace {
    pub(crate) fn handle_vault_pick(&mut self, prompt: crate::local_folders::SwitchPrompt, cx: &mut Context<Self>) {
        match &prompt.target.kind {
            fdl_core::vault::TargetKind::Empty if prompt.target.source_has_notes => {
                let mode = if prompt.target.can_migrate { fdl_core::vault::SwitchMode::Move } else { fdl_core::vault::SwitchMode::DirectOpen };
                self.vault_switch = Some(VaultSwitchDialog { prompt, mode, big_confirm: false });
                cx.notify();
            }
            fdl_core::vault::TargetKind::OtherFiles { big: true, .. } => {
                self.vault_switch = Some(VaultSwitchDialog { prompt, mode: fdl_core::vault::SwitchMode::DirectOpen, big_confirm: true });
                cx.notify();
            }
            _ => self.relocate_folder(prompt.old_key, prompt.target.path, fdl_core::vault::SwitchMode::DirectOpen, cx),
        }
    }

    pub(crate) fn confirm_vault_switch(&mut self, cx: &mut Context<Self>) {
        let Some(dlg) = self.vault_switch.take() else { return };
        self.relocate_folder(dlg.prompt.old_key, dlg.prompt.target.path, dlg.mode, cx);
        cx.notify();
    }

    pub(crate) fn render_vault_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.vault_switch.as_ref()?;
        let g = crate::design::geo();
        let ws_esc = cx.entity().downgrade();
        let ws_enter = ws_esc.clone();
        let mut dialog = Dialog::new("vault-switch-dialog")
            .keys(&self.dialog_focus,
                move |_, cx| { let _ = ws_esc.update(cx, |w, cx| { w.vault_switch = None; cx.notify(); }); },
                Some(move |_: &mut Window, cx: &mut App| { let _ = ws_enter.update(cx, |w, cx| w.confirm_vault_switch(cx)); }))
            .w(px(480.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(cx.listener(|w, _, _, cx| { w.vault_switch = None; cx.notify(); }));
        if dlg.big_confirm {
            dialog = dialog
                .title(tr("切换到这个文件夹？", "Switch to this folder?"))
                .description(crate::localized_format!("「{}」中已有大量非笔记文件。切换后 Oh My Notes 只会读写其中的笔记文档，不会修改其他文件。", "“{}” contains many non-note files. Oh My Notes only reads and writes note documents and leaves other files alone.", dlg.prompt.target.name));
        } else {
            let can_migrate = dlg.prompt.target.can_migrate;
            let option = |id: &'static str, mode: fdl_core::vault::SwitchMode, title: &'static str, detail: &'static str, disabled: bool| {
                let on = dlg.mode == mode;
                div().id(id).w_full().px(px(12.)).py(px(10.)).rounded(px(g.field_r)).border_1()
                    .border_color(if on { color::primary() } else { color::border() })
                    .when(on, |d| d.bg(color::accent()))
                    .when(disabled, |d| d.opacity(0.5))
                    .when(!disabled, |d| d.cursor_control().hover(|s| s.border_color(color::ring())))
                    .flex().items_start().gap(px(10.))
                    .child(div().pt(px(2.)).child(Radio::new(on).disabled(disabled)))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                        .child(div().text_size(px(theme::ui_font())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(title))
                        .child(div().text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 5.)).text_color(color::muted_foreground()).child(detail)))
                    .when(!disabled, |d| d.on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(s) = w.vault_switch.as_mut() { s.mode = mode; cx.notify(); }
                    })))
            };
            dialog = dialog
                .title(tr("迁移笔记文件夹", "Move note folder"))
                .description(crate::localized_format!("目标文件夹「{}」为空。请选择如何处理现有笔记：", "The destination folder “{}” is empty. Choose what to do with your existing notes:", dlg.prompt.target.name))
                .child(div().flex().flex_col().gap(px(8.))
                    .child(option("vault-mode-move", fdl_core::vault::SwitchMode::Move,
                        tr("移动现有笔记到新目录", "Move existing notes to the new directory"),
                        tr("将当前文件夹中的全部笔记、附件和文件夹元数据移到新位置。", "Moves all notes, attachments, and folder metadata from the current folder to the new location."),
                        !can_migrate))
                    .child(option("vault-mode-copy", fdl_core::vault::SwitchMode::Copy,
                        tr("复制现有笔记到新目录", "Copy existing notes to the new directory"),
                        tr("复制一份到新位置并切换过去，原文件夹保留不变。", "Copies everything to the new location and switches to it; the original folder stays untouched."),
                        !can_migrate))
                    .child(option("vault-mode-direct", fdl_core::vault::SwitchMode::DirectOpen,
                        tr("直接打开这个空文件夹", "Open this empty folder directly"),
                        tr("不迁移现有文件，直接从这个空白文件夹开始记录。", "Starts fresh in the empty folder without moving or copying existing notes."),
                        false))
                    .when(!can_migrate && dlg.prompt.target.nested, |d| d.child(
                        div().pt(px(2.)).text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 5.)).text_color(color::muted_foreground())
                            .child(crate::local_folders::vault_error_message(&fdl_core::vault::VaultError::NestedMigration)))));
        }
        let ok_label = if dlg.big_confirm { tr("确认切换", "Switch Folder") } else { tr("确认迁移", "Confirm") };
        let dialog = dialog.footer(div().flex().justify_end().gap(px(8.))
            .child(Button::outline("vault-switch-cancel").label(tr("取消", "Cancel")).min_w(px(80.)).on_click(cx.listener(|w, _, _, cx| { w.vault_switch = None; cx.notify(); })))
            .child(Button::primary("vault-switch-ok").label(ok_label).min_w(px(88.)).autofocus().on_click(cx.listener(|w, _, _, cx| w.confirm_vault_switch(cx)))));
        Some(deferred(scrim().id("vault-switch-mask")
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| { cx.stop_propagation(); w.vault_switch = None; cx.notify(); }))
            .child(dialog)).with_priority(3).into_any_element())
    }

    fn note_folders_group(&self, cx: &mut Context<Self>) -> Div {
        let g = crate::design::geo();
        let fixed = self.store.is_fixed();
        let folders = self.store.top_spaces();
        let mut rows: Vec<AnyElement> = vec![];
        if folders.is_empty() {
            rows.push(div().w_full().px(px(g.item_px)).py(px(g.item_py))
                .text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground())
                .child(tr("还没有添加空间。可添加已有文件夹作为空间，或新建一个本地文件夹。", "No spaces added yet. Add an existing folder as a space, or create a new local folder below."))
                .into_any_element());
        } else {
            for (idx, (key, name, path, err, meta)) in folders.into_iter().enumerate() {
                let missing = err.is_some();
                let is_default = !missing && idx == 0;
                let shown = format_dir_display(&path);
                let full = path.display().to_string();
                let drive = (!missing).then(|| sync_drive_label(&path)).flatten();
                let icon_box = {
                    let (bg, fg, rim) = note_folder_badge_colors(&meta, missing, theme::dark());
                    let base = div().size(px(28.)).flex_none().rounded(px(g.field_sm_r)).bg(bg).border_1().border_color(rim).flex().items_center().justify_center();
                    if missing {
                        base.child(ui::icon("folder", 15., fg))
                    } else if let Some(em) = meta.space_icon.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        base.child(div().text_size(px(15.)).line_height(px(18.)).child(em.to_string()))
                    } else {
                        let sym = crate::themes::space_theme::resolved_space_symbol(meta.space_symbol.as_deref());
                        base.child(ui::icon(sym, 15., fg))
                    }
                };
                let reveal_path = path.clone();
                let menu_id: SharedString = format!("folder-more-{key}").into();
                let menu_open = self.pref_menu.as_ref().is_some_and(|m| m.id == menu_id);
                let anchors = self.pref_anchors.clone();
                let anchor_id = menu_id.clone();
                let click_id = menu_id.clone();
                let k_act = key.clone();
                let name_act = name.clone();
                let path_act = path.clone();
                let more_btn = (!fixed).then(|| {
                    Button::ghost(menu_id.clone()).sized(ButtonSize::Sm).icon("ellipsis").selected(menu_open)
                        .tip(tr("更多操作", "More actions"), None)
                        .relative()
                        .child(canvas(move |b, _, _| { anchors.borrow_mut().insert(anchor_id.clone(), b); }, |_, _, _, _| {}).absolute().inset_0())
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.lang_menu = None;
                            if menu_open {
                                w.pref_menu = None;
                                return cx.notify();
                            }
                            let (mut labels, mut acts): (Vec<SharedString>, Vec<u8>) = (vec![], vec![]);
                            if missing {
                                labels.push(tr("重新查找", "Look again").into());
                                acts.push(1);
                                labels.push(tr("定位新位置…", "Locate folder…").into());
                                acts.push(2);
                            } else {
                                if !is_default {
                                    labels.push(tr("设为默认空间", "Set as default space").into());
                                    acts.push(3);
                                }
                                if crate::local_folders::can_reveal() {
                                    labels.push(crate::local_folders::show_in_files().into());
                                    acts.push(4);
                                }
                                labels.push(tr("迁移位置…", "Move location…").into());
                                acts.push(2);
                            }
                            let danger = labels.len();
                            labels.push(tr("从列表中移除…", "Remove from list…").into());
                            acts.push(5);
                            let (k, n, p) = (k_act.clone(), name_act.clone(), path_act.clone());
                            w.pref_menu = Some(PrefMenu::actions(
                                click_id.clone(),
                                labels,
                                Some(danger),
                                std::rc::Rc::new(move |w, i, cx| match acts.get(i).copied() {
                                    Some(1) => w.retry_missing_folder(&k, cx),
                                    Some(2) => w.pick_relocate_folder(Some(k.clone()), cx, Workspace::handle_vault_pick),
                                    Some(3) => w.set_default_folder(&k, cx),
                                    Some(4) => w.reveal_data_dir(&p, cx),
                                    Some(5) => { w.confirm = Some(crate::app::Confirm::RemoveFolder(k.clone(), n.clone())); cx.notify(); }
                                    _ => {}
                                }),
                            ));
                            cx.notify();
                        }))
                });
                let reveal_btn = (!missing && crate::local_folders::can_reveal()).then(|| {
                    Button::ghost(SharedString::from(format!("folder-reveal-{key}"))).sized(ButtonSize::Sm).icon("folder")
                        .tip(crate::local_folders::show_in_files(), None)
                        .on_click(cx.listener(move |w, _, _, cx| w.reveal_data_dir(&reveal_path, cx)))
                });
                let item = div().w_full().px(px(g.item_px)).py(px(g.item_py - 1.)).flex().items_center().justify_between().gap(px(12.))
                    .child(div().flex_1().min_w_0().flex().items_center().gap(px(10.))
                        .child(icon_box)
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                            .child(div().w_full().flex().items_center().gap(px(6.))
                                .child(div().min_w_0().truncate().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(name))
                                .when(is_default, |d| d.child(Badge::new(tr("默认", "Default"))))
                                .when(missing, |d| d.child(Badge::destructive(tr("找不到文件夹", "Missing"))))
                                .when_some(drive, |d, label| d.child(Badge::outline(label))))
                            .child(div().id(SharedString::from(format!("folder-path-{key}"))).w_full().truncate()
                                .font_family(theme::MONO_FONT).text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground())
                                .tip(&full, None).child(shown))))
                    .child(div().flex_none().flex().items_center().gap(px(4.))
                        .children(reveal_btn)
                        .children(more_btn));
                rows.push(item.into_any_element());
            }
        }
        let footer_hint = if fixed {
            tr("当前笔记文件夹由环境变量 OH_MY_NOTES_HOME 固定，无法在设置中更改。", "Fixed by the OH_MY_NOTES_HOME environment variable and cannot be changed in Settings.")
        } else {
            tr("每个空间以普通文件保存在本地文件夹中，可自由添加或移除；第一个空间为默认位置。", "Each space stores notes as plain files in a local folder; the first space is your default location.")
        };
        let add_btn = Button::outline("note-folders-add").sized(ButtonSize::Sm).icon("folder").label(tr("添加空间…", "Add Space…")).disabled(fixed)
            .when(fixed, |b| b.tip(tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), None))
            .when(!fixed, |b| b.on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx))));
        let new_btn = Button::outline("note-folders-new").sized(ButtonSize::Sm).icon("folder-plus").label(tr("新建文件夹…", "New Folder…")).disabled(fixed)
            .when(fixed, |b| b.tip(tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), None))
            .when(!fixed, |b| b.on_click(cx.listener(|w, _, window, cx| w.pick_new_folder(window, cx))));
        rows.push(div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().items_center().justify_between().gap(px(12.))
            .child(div().flex_1().min_w_0().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground()).child(footer_hint))
            .child(div().flex_none().flex().items_center().gap(px(8.)).child(add_btn).child(new_btn))
            .into_any_element());
        group("group-note-folders", Some(tr("笔记空间", "Note spaces")), rows)
    }

    fn app_data_group(&self, cx: &mut Context<Self>) -> Div {
        let g = crate::design::geo();
        let portable = fdl_core::app_dirs::portable().is_some();
        let backup_row = div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_wrap().items_center().justify_between().gap_x(px(14.)).gap_y(px(10.))
            .child(div().flex_grow(1.).flex_shrink(1.).flex_basis(px(200.)).min_w_0().flex().flex_col().gap(px(3.))
                .child(div().flex().items_center().gap(px(6.))
                    .child(div().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground())
                        .child(ui::ui_text(tr("备份与迁移配置", "Backup & transfer"))))
                    .when(portable, |d| d.child(Badge::new(tr("便携模式", "Portable")))))
                .child(div().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground())
                    .child(ui::ui_para(tr(
                        "偏好设置、主题、快捷键、词典以及空间配置由应用自动管理，请仅通过导出与导入进行备份或迁移。不包含笔记内容和同步凭据。",
                        "Preferences, themes, shortcuts, dictionary, and Space settings are managed automatically by the app. Back up or transfer them using Export and Import (notes and sync credentials are excluded).",
                    )))))
            .child(div().flex_none().max_w_full().flex().items_center().gap(px(8.))
                .child(Button::outline("app-data-export").sized(ButtonSize::Sm).icon("export").label(tr("导出数据…", "Export…"))
                    .on_click(cx.listener(|w, _, window, cx| w.export_app_data_dialog(window, cx))))
                .child(Button::outline("app-data-import").sized(ButtonSize::Sm).icon("import").label(tr("导入数据…", "Import…"))
                    .on_click(cx.listener(|w, _, window, cx| w.import_app_data_dialog(window, cx)))));
        group("group-app-data", Some(tr("应用数据", "App data")), vec![backup_row.into_any_element()])
    }

    fn glass_opacity_row(&self, cx: &mut Context<Self>) -> Div {
        let g = crate::design::geo();
        let v = theme::glass_opacity();
        let pct = (v * 100.).round() as u32;
        let badge_text = format!("{pct}% {}", glass_mode_label(v));
        let supported = theme::glass();
        let note = if !supported {
            tr("当前系统不支持窗口毛玻璃效果，窗口以实色显示。", "Window translucency is unavailable on this system; windows stay opaque.")
        } else if crate::native_header::has_liquid_glass() {
            tr("调节 macOS 液态玻璃通透度：0% 为纯粹玻璃，100% 切换为实色背景。", "Adjust macOS Liquid Glass translucency: 0% is pure glass, 100% switches to a solid background.")
        } else {
            tr("调节窗口的毛玻璃通透度：0% 更通透，100% 切换为实色背景。", "Adjust window frosted glass translucency: 0% is clearer, 100% switches to a solid background.")
        };
        let ws_end = cx.entity().downgrade();
        let slider = Slider::new("pref-glass-opacity", v)
            .ticks(&theme::GLASS_TICKS)
            .snap(0.025)
            .step(0.05)
            .disabled(!supported)
            .on_change(|next, window, cx| {
                let cur_win = window.window_handle().window_id();
                theme::set_glass_opacity_live(next);
                window.set_background_appearance(theme::desired_window_background_for_fs(next, true, window.is_fullscreen()));
                for w in cx.windows() {
                    if w.window_id() != cur_win && let Some(h) = w.downcast::<Workspace>() {
                        let _ = h.update(cx, |_, win, _| win.set_background_appearance(theme::desired_window_background_for_fs(next, true, win.is_fullscreen())));
                    }
                }
                cx.refresh_windows();
            })
            .on_change_end(move |next, window, cx| {
                let cur_win = window.window_handle().window_id();
                theme::set_glass_opacity_live(next);
                window.set_background_appearance(theme::desired_window_background_for_fs(next, false, window.is_fullscreen()));
                let _ = ws_end.update(cx, |w, cx| {
                    w.set_pref(|p| {
                        p.glass_opacity = Some(next);
                        p.opaque_window = next >= 0.999;
                    }, cx);
                });
                for w in cx.windows() {
                    if w.window_id() != cur_win && let Some(h) = w.downcast::<Workspace>() {
                        let _ = h.update(cx, |_, win, _| win.set_background_appearance(theme::desired_window_background_for_fs(next, false, win.is_fullscreen())));
                    }
                }
                cx.refresh_windows();
            });
        let title = if crate::native_header::has_liquid_glass() { tr("液态玻璃透明度", "Liquid Glass") } else { tr("窗口磨砂透明度", "Window translucency") };
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(div().w_full().flex().items_center().justify_between().gap(px(12.))
                .child(div().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(title))
                .child(Badge::new(badge_text)))
            .child(div().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground()).child(note))
            .child(slider)
            .child(div().w_full().flex().items_center().justify_between().text_size(px(g.text_xs)).text_color(color::muted_foreground())
                .child(tr("透明", "Clear"))
                .child(tr("最深色调", "Solid")))
    }

    fn glass_whole_app_row(&self, cx: &mut Context<Self>) -> Div {
        let supported = theme::glass();
        let on = prefs().glass_whole_app;
        let control = crate::design::focus::focusable(
            div().id("pref-glass-whole-app").flex_none().flex().items_center().when(supported, |d| d.cursor_control())
                .child(Switch::new(on).disabled(!supported).keyed("pref-glass-whole-app")),
            10.,
        ).disabled(!supported).when(supported, |f| f.on_click(cx.listener(|w, _, window, cx| {
            let next = !prefs().glass_whole_app;
            theme::set_glass_whole_app_live(next);
            window.set_background_appearance(theme::window_background_for_fs(window.is_fullscreen()));
            w.set_pref(move |p| p.glass_whole_app = next, cx);
            let cur_win = window.window_handle().window_id();
            for win in cx.windows() {
                if win.window_id() != cur_win && let Some(h) = win.downcast::<Workspace>() {
                    let _ = h.update(cx, |_, win, _| win.set_background_appearance(theme::window_background_for_fs(win.is_fullscreen())));
                }
            }
            cx.refresh_windows();
        })));
        let detail = if crate::native_header::has_liquid_glass() {
            tr("将液态玻璃通透效果从侧栏扩展到文档画布和设置窗口。", "Extend Liquid Glass translucency beyond the sidebar to the note canvas and settings window.")
        } else {
            tr("将窗口磨砂通透效果从侧栏扩展到文档画布和设置窗口。", "Extend window translucency beyond the sidebar to the note canvas and settings window.")
        };
        row(tr("应用到整个应用", "Apply to entire app"), desc(detail), control)
    }

    fn workbench_atmosphere_row(&self, cx: &mut Context<Self>) -> Div {
        let g = crate::design::geo();
        let active = themes::WorkbenchAtmosphere::parse(&prefs().workbench_atmosphere);
        let dark = theme::dark();
        let mut cards = div().w_full().flex().flex_wrap().items_center().gap(px(10.));
        for atmo in themes::WorkbenchAtmosphere::ALL {
            let picked = atmo == active;
            let card_dark = match atmo.preferred_appearance() {
                Some("dark") => true,
                Some("light") => false,
                _ => dark,
            };
            let id = SharedString::from(format!("workbench-atmosphere-{}", if atmo.id().is_empty() { "default" } else { atmo.id() }));
            let sheet_c: Hsla = rgb(atmo.preview_sheet_hex(card_dark)).into();
            let preview = div()
                .relative()
                .w(px(124.))
                .h(px(64.))
                .rounded(px(g.button_r))
                .overflow_hidden()
                .bg(rgb(atmo.backdrop_hex(card_dark)))
                .border_1()
                .border_color(if picked { color::primary() } else { color::border() })
                .when_some(atmo.image_path(), |d, path| {
                    d.child(img(path).absolute().inset_0().size_full().object_fit(ObjectFit::Cover))
                })
                .child(
                    div()
                        .absolute()
                        .bottom(px(6.))
                        .left(px(8.))
                        .right(px(8.))
                        .h(px(18.))
                        .rounded(px(4.))
                        .bg(Hsla { a: if atmo.image_path().is_some() { 0.88 } else { 0.96 }, ..sheet_c })
                        .border_1()
                        .border_color(color::border()),
                );
            cards = cards.child(
                div()
                    .id(id)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .p(px(4.))
                    .rounded(px(g.button_r + 3.))
                    .border_1()
                    .border_color(if picked { color::primary() } else { gpui::transparent_black() })
                    .bg(if picked { color::accent() } else { gpui::transparent_black() })
                    .cursor_control()
                    .hover(|s| s.border_color(if picked { color::primary() } else { color::ring() }))
                    .child(preview)
                    .child(
                        div()
                            .text_size(px(settings_secondary_px()))
                            .text_color(color::foreground())
                            .when(picked, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(workbench_atmosphere_label(atmo)),
                    )
                    .on_click(cx.listener(move |w, _, window, cx| {
                        let next_id = atmo.id().to_string();
                        let next_app = atmo.preferred_appearance().map(str::to_string);
                        w.set_pref(move |p| {
                            p.workbench_atmosphere = next_id;
                            if let Some(app) = next_app {
                                p.appearance = app;
                            }
                        }, cx);
                        window.set_background_appearance(theme::window_background_for_fs(window.is_fullscreen()));
                        let cur_win = window.window_handle().window_id();
                        for win in cx.windows() {
                            if win.window_id() != cur_win && let Some(h) = win.downcast::<Workspace>() {
                                let _ = h.update(cx, |_, win, _| win.set_background_appearance(theme::window_background_for_fs(win.is_fullscreen())));
                            }
                        }
                        cx.refresh_windows();
                    })),
            );
        }
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(div().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("工作台氛围", "Workbench atmosphere")))
            .child(cards)
    }

    fn paper_preset_row(&self, cx: &mut Context<Self>) -> Div {
        let g = crate::design::geo();
        let active = themes::PaperPreset::parse(&prefs().paper_preset);
        let dark = theme::dark();
        let mut swatches = div().flex().flex_wrap().items_center().gap(px(8.));
        for preset in themes::PaperPreset::ALL {
            let picked = preset == active;
            let (fill, accent) = match preset.palette(dark) {
                Some(pal) => (rgb(pal.paper).into(), Some(rgb(pal.accent).into())),
                None => (Theme::bg_body(), None),
            };
            let id = SharedString::from(format!("paper-preset-{}", if preset.id().is_empty() { "default" } else { preset.id() }));
            let dot = div().size(px(14.)).flex_none().rounded_full().bg(fill).border_1().border_color(color::border())
                .flex().items_center().justify_center()
                .when_some(accent, |d, c: Hsla| d.child(div().size(px(5.)).rounded_full().bg(c)));
            swatches = swatches.child(
                div().id(id).h(px(g.button_sm_h)).px(px(10.)).rounded(px(g.button_r)).border_1()
                    .border_color(if picked { color::primary() } else { color::border() })
                    .bg(if picked { color::accent() } else { color::field() })
                    .flex().items_center().gap(px(7.)).cursor_control()
                    .hover(|s| s.border_color(color::ring()))
                    .child(dot)
                    .child(div().text_size(px(settings_secondary_px())).text_color(color::foreground()).when(picked, |d| d.font_weight(FontWeight::MEDIUM)).child(paper_preset_label(preset)))
                    .on_click(cx.listener(move |w, _, _, cx| w.set_pref(move |p| p.paper_preset = preset.id().into(), cx))),
            );
        }
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(div().flex().flex_col().gap(px(3.))
                .child(div().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("纸张色调", "Paper tone")))
                .child(div().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground())
                    .child(tr("为文档编辑页叠加柔和的护眼纸张配色，深浅色模式都会自动适配。", "Applies a soft reading paper tint to the document canvas, adapting automatically to light and dark modes."))))
            .child(swatches)
    }
}

impl Workspace {
    pub(crate) fn render_theme_menu(&self, _window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focused = self.theme_menu.as_ref()?;
        if self.view != View::Settings || self.settings_page != Page::Appearance { return None }
        let current = prefs().theme_id();
        let list = themes::themes();
        let rows: Vec<AnyElement> = list.iter().map(|t| {
            let g = SharedString::from(format!("theme-opt-{}", t.id));
            let (id, hover_id) = (t.id.clone(), t.id.clone());
            MenuItem::new(g).label(t.name().to_string()).selected(&t.id == focused)
                .children(badge(t).map(|b| crate::design::Badge::new(label(b))))
                .checked(t.id == current)
                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered && w.theme_menu.as_ref() != Some(&hover_id) { w.theme_menu = Some(hover_id.clone()); cx.notify(); }))
                .on_click(cx.listener(move |w, _, _, cx| apply_theme(w, id.clone(), cx)))
                .into_any_element()
        }).collect();
        drop(list);
        let b = self.theme_anchor.get()?;
        let anchor = self.theme_anchor.clone();
        let menu = Popover::new("theme-menu")
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if anchor.get().is_some_and(|b| b.contains(&ev.position)) { return }
                w.theme_menu = None;
                cx.notify();
            }))
            .child({ let h = crate::design::scroll::handle("theme-menu-list"); crate::design::scroll::make_room(div().id("theme-menu-list").w(px(220.)).max_h(px(302.)).overflow_y_scroll().track_scroll(&h).py(px(menu::PAD)).flex().flex_col(), "theme-menu-list", menu::PAD).children(rows).child(crate::design::scroll::bar("theme-menu-list", &h, crate::design::geo().menu_r)) });
        Some(deferred({ let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None); anchored().anchor(corner).position(pos) }.snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(2).into_any_element())
    }

    pub(crate) fn select<L: Into<SharedString>>(&self, id: &'static str, labels: Vec<L>, selected: usize, on: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + 'static, cx: &mut Context<Self>) -> Field {
        let labels: Vec<SharedString> = labels.into_iter().map(Into::into).collect();
        let open = self.pref_menu.as_ref().is_some_and(|m| m.id == id);
        let anchors = self.pref_anchors.clone();
        let on: std::rc::Rc<dyn Fn(&mut Workspace, usize, &mut Context<Workspace>)> = std::rc::Rc::new(on);
        popup_button(id, labels.get(selected).cloned().unwrap_or_default(), open)
            .child(canvas(move |b, _, _| { anchors.borrow_mut().insert(id.into(), b); }, |_, _, _, _| {}).absolute().inset_0())
            .relative()
            .on_click(cx.listener(move |w, _, _, cx| {
                w.lang_menu = None;
                w.pref_menu = (!open).then(|| PrefMenu { id: id.into(), labels: labels.clone(), actions: None, selected, focused: selected, on: on.clone() });
                cx.notify();
            }))
    }

    pub(crate) fn render_pref_menu(&self, _window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.pref_menu.as_ref()?;
        if self.view != View::Settings || !matches!(self.settings_page, Page::General | Page::Editing | Page::Sync) { return None }
        let rows = m.labels.iter().enumerate().map(|(i, label)| {
            let g = SharedString::from(format!("{}-opt-{i}", m.id));
            let item = MenuItem::new(g).label(self::label(label)).selected(i == m.focused);
            match m.actions { Some(danger) => item.destructive(danger == Some(i)), None => item.checked(i == m.selected) }
                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered && let Some(m) = &mut w.pref_menu && m.focused != i { m.focused = i; cx.notify(); }))
                .on_click(cx.listener(move |w, _, _, cx| w.pick_pref(i, cx)))
        }).collect::<Vec<_>>();
        let b = *self.pref_anchors.borrow().get(&m.id)?;
        let anchors = self.pref_anchors.clone();
        let id = m.id.clone();
        let menu = Popover::new("pref-menu").menu().w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if anchors.borrow().get(&id).is_some_and(|b| b.contains(&ev.position)) { return }
                w.pref_menu = None;
                cx.notify();
            }))
            .children(rows);
        { let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None); Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(pos, corner)))).with_priority(2).into_any_element()) }
    }

    fn pick_pref(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(m) = self.pref_menu.take() else { return };
        (m.on)(self, i, cx);
        cx.notify();
    }

    pub(crate) fn toggle_font_menu(&mut self, target: FontTarget, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_menu.is_some() {
            self.close_font_menu(cx);
            window.focus(&self.focus, cx);
            return;
        }
        crate::font_classes::scan(cx);
        if target == FontTarget::Doc {
            for e in crate::font_downloads::listed() {
                if crate::font_downloads::on_disk(&e.id) && crate::font_downloads::fonts(&e.id).is_none() { crate::font_downloads::want(&e.id, crate::font_downloads::Mode::Cache); }
            }
        }
        let field = cx.new(|cx| TextField::new("搜索字体", cx));
        let sub = cx.subscribe_in(&field, window, |w, _, ev: &TextFieldEvent, window, cx| {
            match ev {
                TextFieldEvent::Changed => if let Some(m) = &mut w.font_menu { m.focused = None; m.scroll.scroll_to_item(0, ScrollStrategy::Top); },
                TextFieldEvent::Down | TextFieldEvent::Up => w.move_font_focus(*ev == TextFieldEvent::Down, cx),
                TextFieldEvent::Submit => w.pick_focused_font(window, cx),
                TextFieldEvent::Cancel => { w.close_font_menu(cx); window.focus(&w.focus, cx); }
                _ => {}
            }
            cx.notify();
        });
        let focus = field.focus_handle(cx);
        let scroll = UniformListScrollHandle::new();
        let current = target.current();
        if let Some(i) = font_choices("", target, false, cx).iter().position(|c| matches!(c, Choice::Font { family, flat: false, .. } if family.eq_ignore_ascii_case(&current))) { scroll.scroll_to_item(i, ScrollStrategy::Center); }
        self.font_menu = Some(FontMenu { field, target, focused: None, others: false, previewing: None, preview_task: None, scroll, _sub: sub });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn close_font_menu(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.font_menu.take() else { return };
        if m.previewing.is_some() { self.show_font(m.target, None, cx); }
        cx.notify();
    }

    fn show_font(&mut self, target: FontTarget, family: Option<&str>, cx: &mut Context<Self>) {
        let saved = target.current();
        let family = family.unwrap_or(&saved);
        crate::fonts::probe(family, cx);
        target.show(family);
        refresh_all(self, cx);
    }

    fn preview_font(&mut self, key: String, row: usize, cx: &mut Context<Self>) {
        let Some(m) = &mut self.font_menu else { return };
        if m.focused == Some(row) && m.preview_task.is_some() { return }
        m.focused = Some(row);
        let target = m.target;
        m.preview_task = Some(cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(140)).await;
            let _ = w.update(cx, |w, cx| {
                let Some(family) = key_family(&key, cx) else { return };
                let Some(m) = &mut w.font_menu else { return };
                if m.previewing.as_deref() == Some(family.as_str()) { return }
                m.previewing = Some(family.clone());
                w.show_font(target, Some(&family), cx);
            });
        }));
        cx.notify();
    }

    pub(crate) fn render_font_menu(&self, _window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.font_menu.as_ref()?;
        if self.view != View::Settings || self.settings_page != Page::Appearance { return None }
        let target = menu.target;
        let current = target.current();
        let choices = std::rc::Rc::new(font_choices(&menu.field.read(cx).query(), target, menu.others, cx));
        let n = choices.len();
        let focused = menu.focused;
        let list = if n == 0 {
            div().px(px(10.)).py(px(6.)).text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 5.))
                .text_color(Theme::text_caption()).child(tr("没有匹配的字体", "No matching font")).into_any_element()
        } else {
            crate::design::scroll::make_room(uniform_list("font-list", n, cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| {
                    let g = SharedString::from(format!("font-{}-{i}", target.key()));
                    match &choices[i] {
                        Choice::Header(label) => MenuLabel::new(label.clone()).h(px(menu::ROW_H)).into_any_element(),
                        Choice::Others(count, open) => {
                            let open = *open;
                            div().w_full().flex().flex_col().child(MenuItem::new(g.clone()).icon(if open { "chevron-down" } else { "chevron-right" })
                                .child(div().flex_1().text_color(crate::design::color::muted_foreground()).child(crate::localized_format!("其他语言和符号（{}）", "Other scripts and symbols ({})", count)))
                                .on_click(cx.listener(move |w, _, _, cx| { if let Some(m) = &mut w.font_menu { m.others = !open; m.focused = None; } cx.notify(); }))).into_any_element()
                        }
                        Choice::Reset => {
                            let picked = current.is_empty();
                            div().w_full().flex().flex_col().child(MenuItem::new(g.clone()).selected(focused == Some(i)).label(target.reset_label()).checked(picked)
                                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered { w.preview_font(String::new(), i, cx) }))
                                .on_click(cx.listener(move |w, _, window, cx| w.pick_font(String::new(), target, window, cx)))).into_any_element()
                        }
                        c @ Choice::Font { family, dl, flat } => font_row(family, *dl, *flat, g, focused == Some(i), &current, (c.key().unwrap_or_default(), i, target), cx).into_any_element(),
                    }
                }).collect()
            }))
            .track_scroll(&menu.scroll)
            .h(px((n as f32 * menu::ROW_H).min(420.))), "font-list", menu::PAD)
            .into_any_element()
        };
        let search = div().p(px(menu::PAD))
            .child(Field::new("font-search").sized(FieldSize::Sm)
                .child(crate::design::icon("search", 14., crate::design::color::muted_foreground()))
                .child(div().flex_1().min_w_0().child(menu.field.clone())));
        let b = *self.font_anchors.borrow().get(target.key())?;
        let bar_handle = menu.scroll.0.borrow().base_handle.clone();
        let anchors = self.font_anchors.clone();
        let key = target.key();
        let popup = Popover::new("font-menu").flex()
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                if anchors.borrow().get(key).is_some_and(|b| b.contains(&ev.position)) { return }
                w.close_font_menu(cx);
                window.focus(&w.focus, cx);
            }))
            .child(div().w(px(460.)).flex().flex_col()
                .child(search)
                .child(div().relative().pb(px(menu::PAD)).child(list)
                    .when(n > 0, |d| d.child(crate::design::scroll::bar_corners("font-list", &bar_handle, 0., (crate::design::geo().menu_r - menu::PAD).max(0.))))));
        Some(deferred({ let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None); anchored().anchor(corner).position(pos) }.snap_to_window_with_margin(crate::design::menu::margin()).child(popup)).with_priority(2).into_any_element())
    }

    fn pick_font(&mut self, family: String, target: FontTarget, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = family.strip_prefix(DOWNLOAD) { return self.pick_download(id, window, cx) }
        let previewed = self.font_menu.take().is_some_and(|m| m.previewing.is_some());
        window.focus(&self.focus, cx);
        let recent = family.clone();
        self.set_pref(move |p| {
            let list = match target { FontTarget::Doc => &mut p.recent_doc_fonts, FontTarget::Code => &mut p.recent_code_fonts, FontTarget::Ui => &mut p.recent_ui_fonts };
            if !recent.is_empty() {
                list.retain(|f| !f.eq_ignore_ascii_case(&recent));
                list.insert(0, recent.clone());
                list.truncate(5);
            }
            match target {
                FontTarget::Doc => p.doc_family = family,
                FontTarget::Code => p.code_family = family,
                FontTarget::Ui => p.ui_family = family,
            }
        }, cx);
        if previewed { self.show_font(target, None, cx); }
    }

    fn toggle_favorite(&mut self, family: &str, cx: &mut Context<Self>) {
        let family = family.to_string();
        self.set_pref(move |p| {
            if p.font_favorites.iter().any(|f| f.eq_ignore_ascii_case(&family)) { p.font_favorites.retain(|f| !f.eq_ignore_ascii_case(&family)); }
            else { p.font_favorites.insert(0, family); }
        }, cx);
    }

    fn move_font_focus(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(menu) = &self.font_menu else { return };
        let choices = font_choices(&menu.field.read(cx).query(), menu.target, menu.others, cx);
        let rows: Vec<(usize, String)> = choices.iter().enumerate().filter_map(|(i, c)| c.key().map(|k| (i, k))).collect();
        if rows.is_empty() { return }
        let current = menu.target.current();
        let at = match menu.focused {
            Some(r) => rows.iter().position(|(i, _)| *i == r),
            None => rows.iter().position(|(i, k)| !k.is_empty() && k.eq_ignore_ascii_case(&current) && matches!(choices[*i], Choice::Font { flat: false, .. })),
        };
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(i), true) => (i + 1).min(rows.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        let (row, key) = rows[next].clone();
        if let Some(m) = &mut self.font_menu { m.scroll.scroll_to_item(row, ScrollStrategy::Nearest); }
        self.preview_font(key, row, cx);
    }

    fn pick_focused_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.font_menu.as_ref().and_then(|m| {
            let choices = font_choices(&m.field.read(cx).query(), m.target, m.others, cx);
            let key = match m.focused { Some(r) => choices.get(r).and_then(Choice::key), None => choices.iter().find_map(Choice::key) };
            key.map(|k| (k, m.target))
        });
        if let Some((key, target)) = picked { self.pick_font(key, target, window, cx); }
    }

    fn pick_download(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::font_downloads as fd;
        let Some(e) = fd::entry(id) else { return };
        if fd::fonts(id).is_some() && fd::register(id, cx.text_system()) || crate::fonts::installed(&e.family, cx) && !fd::registered(id) {
            crate::fonts::added(&e.family);
            let family = e.family.clone();
            return self.pick_font(family, FontTarget::Doc, window, cx);
        }
        *PENDING_DOC.lock().unwrap() = Some(id.to_string());
        fd::want(id, if fd::on_disk(id) { fd::Mode::Cache } else { fd::Mode::Now });
        cx.notify();
    }

    fn delete_download(&mut self, id: &str, cx: &mut Context<Self>) {
        use crate::font_downloads as fd;
        let Some(e) = fd::entry(id) else { return };
        if let Err(err) = fd::delete(id) {
            return self.show_toast_kind(ui::ToastKind::Error, &format!("{}: {err}", tr("删除失败", "Deleting failed")), cx);
        }
        if prefs().doc_family.eq_ignore_ascii_case(&e.family) { self.set_pref(|p| p.doc_family.clear(), cx); }
        let t = if id == fd::XIAOLAI { crate::design::Toast::new(ui::ToastKind::Success, tr("已删除", "Deleted")).description(tr("画板需要中文手写字体时会重新下载", "Boards download the handwriting font again when they need it")) }
            else { crate::design::Toast::new(ui::ToastKind::Success, crate::localized_format!("已删除 {}", "Deleted {}", e.name())) };
        self.show_toast_with(t, cx);
    }

    pub(crate) fn pref_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(m) = &mut self.pref_menu else { return false };
        match key {
            "escape" => self.pref_menu = None,
            "up" => m.focused = m.focused.saturating_sub(1),
            "down" => m.focused = (m.focused + 1).min(m.labels.len().saturating_sub(1)),
            "enter" | "space" => { let i = m.focused; self.pick_pref(i, cx); return true }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn render_lang_menu(&self, _window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focused = self.lang_menu?;
        if self.view != View::Settings || self.settings_page != Page::General { return None }
        let current = prefs().lang();
        let rows = Lang::ALL.map(|l| {
            let g = SharedString::from(format!("lang-opt-{}", l.code()));
            MenuItem::new(g).label(l.name()).selected(l == focused).checked(l == current)
                .on_hover(cx.listener(move |w, hovered: &bool, _, cx| if *hovered && w.lang_menu != Some(l) { w.lang_menu = Some(l); cx.notify(); }))
                .on_click(cx.listener(move |w, _, _, cx| w.pick_lang(l, cx)))
        });
        let b = self.lang_anchor.get()?;
        let anchor = self.lang_anchor.clone();
        let menu = Popover::new("lang-menu").menu().w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if anchor.get().is_some_and(|b| b.contains(&ev.position)) { return }
                w.lang_menu = None;
                cx.notify();
            }))
            .children(rows);
        { let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None); Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(pos, corner)))).with_priority(2).into_any_element()) }
    }

    pub(crate) fn lang_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let at = self.lang_menu.map_or(0, |l| l as usize);
        match key {
            "escape" => self.lang_menu = None,
            "up" => self.lang_menu = Some(Lang::ALL[at.saturating_sub(1)]),
            "down" => self.lang_menu = Some(Lang::ALL[(at + 1).min(Lang::ALL.len() - 1)]),
            "enter" | "space" => { self.pick_lang(Lang::ALL[at], cx); return true }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn theme_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let ids: Vec<String> = themes::themes().iter().map(|t| t.id.clone()).collect();
        let at = self.theme_menu.as_ref().and_then(|p| ids.iter().position(|id| id == p)).unwrap_or(0);
        match key {
            "escape" => self.theme_menu = None,
            "up" => self.theme_menu = Some(ids[at.saturating_sub(1)].clone()),
            "down" => self.theme_menu = Some(ids[(at + 1).min(ids.len().saturating_sub(1))].clone()),
            "enter" | "space" => { apply_theme(self, ids[at].clone(), cx); return true }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Workspace {
    pub(crate) fn set_doc_size_soon(&mut self, pref: String, cx: &mut Context<Self>) {
        let mut p = prefs();
        p.doc_size = pref.clone();
        apply(p);
        refresh_all(self, cx);
        cx.notify();
        let turn = DOC_SIZE_GEN.with(|g| { g.set(g.get() + 1); g.get() });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            let _ = this.update(cx, |w, cx| if DOC_SIZE_GEN.with(|g| g.get()) == turn { w.set_pref(|p| p.doc_size = pref, cx) });
        }).detach();
    }

    fn pick_lang(&mut self, l: Lang, cx: &mut Context<Self>) {
        self.lang_menu = None;
        self.set_pref(|p| p.set_lang(l), cx);
    }

    pub(crate) fn set_pref(&mut self, f: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        let old = prefs();
        let mut p = old.clone();
        f(&mut p);
        if let Err(e) = save(&p) {
            self.show_toast_kind(ui::ToastKind::Error, &format!("{}: {e}", tr("设置保存失败", "Saving settings failed")), cx);
            return;
        }
        if old.auto_update && !p.auto_update { crate::update::on_auto_update_disabled(cx); }
        if !old.auto_update && p.auto_update { crate::update::on_auto_update_enabled(cx); }
        if p.outline_mode != old.outline_mode {
            let pinned = outline_initial_pinned_of(&p);
            for_each_editor(self, cx, |e, cx| if !e.board_file && !e.table_file && !e.embedded { e.cat_pinned = pinned; e.cat_float = false; cx.notify(); });
        }
        if p.appearance != old.appearance { apply_appearance(&p.appearance); }
        if p.close_to_tray != old.close_to_tray { crate::tray::sync(); }
        if p.doc_family != old.doc_family { crate::fonts::probe(&p.doc_family, cx); }
        if p.ui_family != old.ui_family { crate::fonts::probe(&p.ui_family, cx); }
        if p.code_family != old.code_family { crate::fonts::probe(&p.code_family, cx); }
        if (p.vim, p.vim_ime) != (old.vim, old.vim_ime) { for_each_editor(self, cx, |e, cx| e.vim_pref_changed(cx)); }
        if p.emoji_style != old.emoji_style { themes::touch(); }
        let spelling_changed = (p.spell_check, p.grammar_check, &p.spell_lang) != (old.spell_check, old.grammar_check, &old.spell_lang);
        if spelling_changed { crate::spelling::bump(); }
        if p.theme_id() != old.theme_id() || p.paper_preset != old.paper_preset || p.workbench_atmosphere != old.workbench_atmosphere || p.sidebar_density != old.sidebar_density || (p.effective_glass_opacity() - old.effective_glass_opacity()).abs() > 1e-4 || p.glass_whole_app != old.glass_whole_app || p.lang() != old.lang() || p.ui_font != old.ui_font || p.doc_family != old.doc_family || p.doc_size != old.doc_size || p.line_height != old.line_height || p.para_gap != old.para_gap || p.title_size != old.title_size || p.page_width != old.page_width || p.code_family != old.code_family || p.ui_family != old.ui_family || p.doc_info != old.doc_info || p.doc_props != old.doc_props || p.hide_outline != old.hide_outline || p.outline_right != old.outline_right || p.outline_mode != old.outline_mode || p.remote_images != old.remote_images || p.comment_pane != old.comment_pane || p.emoji_style != old.emoji_style || p.smooth_caret != old.smooth_caret || spelling_changed || sync_dark(cx) {
            refresh_all(self, cx);
        }
        cx.notify();
    }

    pub(crate) fn reload_themes(&mut self, cx: &mut Context<Self>) {
        themes::load(&prefs().theme_id(), themes::all_loaded(), || cx.text_system().all_font_names());
        refresh_all(self, cx);
    }

    pub(crate) fn open_settings(&mut self, page: Page, cx: &mut Context<Self>) {
        self.cancel_shortcut_recording(cx);
        if self.view != View::Settings { self.show_view(View::Settings, cx); }
        self.settings_page = page;
        if page == Page::General { crate::autostart::refresh(); }
        if page == Page::Sync { crate::cloud::Cloud::set_view(cx, |v| v.sub = None); crate::cloud::Cloud::check_joins(cx); }
        self.theme_menu = None;
        self.lang_menu = None;
        self.pref_menu = None;
        self.settings_scroll.set_offset(point(px(0.), px(0.)));
        self.shortcut_error = None;
        cx.notify();
    }

    pub(crate) fn render_settings_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        crate::devtools::rows_begin(window);
        let current = (self.view == View::Settings).then_some(self.settings_page);
        let in_trash = self.view == View::Trash;
        let nav_sz = settings_primary_px();
        let nav_lh = settings_primary_lh();
        let nav_h = sb::sidebar_density_px().max(nav_sz + 15.);
        let head_sz = settings_section_px();
        let head_lh = settings_section_lh();
        let nav_row = |page: Option<Page>, cx: &mut Context<Self>| {
            let on = if page.is_some() { page == current } else { in_trash };
            let (title, icon) = page.map_or((tr("回收站", "Trash"), "bin"), |p| (p.title(), p.icon()));
            crate::design::focus::focusable(div().id(SharedString::from(format!("settings-nav-{page:?}"))).h(px(nav_h)).flex().items_center().pl(px(8.)).pr(px(8.)).rounded(px(sb::ROW_R))
                .relative().children(crate::devtools::row_probe(title))
                .text_size(px(nav_sz)).line_height(px(nav_lh)).cursor_default()
                .when(on, |d| d.bg(Theme::sidebar_glass_selected()).text_color(Theme::text()).font_weight(FontWeight::MEDIUM))
                .when(!on, |d| d.text_color(Theme::sidebar_glass_text()).hover(|s| s.bg(Theme::sidebar_glass_hover())))
                .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().mr(px(8.)).child(ui::icon(icon, 16., Theme::icon())))
                .child(ui::ui_text(title)), sb::ROW_R).picked(on)
                .on_click(cx.listener(move |w, _, _, cx| match page { Some(p) => w.open_settings(p, cx), None => w.show_view(View::Trash, cx) }))
        };
        div().w(px(self.sidebar_w(window))).h_full().flex_none().flex().flex_col().text_color(Theme::text()).font_family(theme::ui_family())
            .child(self.sidebar_header(Some(crate::ui::header_icon("settings-back", "arrow-left").relative().child(self.folder_page.track("settings-back")).tip(tr("返回", "Back"), Some("Esc"))
                .on_click(cx.listener(|w, _, _, cx| w.close_settings(cx)))), cx))
            .child(div().px(px(sb::SB_X)).flex().flex_col().gap(px(sb::ROW_GAP))
                .child(div().h(px(nav_h)).flex().items_center().pl(px(4.))
                    .child(div().px(px(4.)).text_size(px(head_sz)).line_height(px(head_lh)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::sidebar_section()).child(tr("设置", "Settings"))))
                .child(crate::design::focus::Roving::new("settings-nav", div().flex().flex_col().gap(px(sb::ROW_GAP)).children(NAV.iter().map(|p| nav_row(*p, cx)).collect::<Vec<_>>())).picks()))
            .into_any_element()
    }

    pub(crate) fn header_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.sidebar_open;
        div().flex().items_center().ml(px(4.)).gap(px(crate::app::HEADER_ACTIONS_GAP))
            .child(crate::ui::sidebar_opener("settings-collapse")
                .tip(if open { tr("收起侧栏", "Hide sidebar") } else { tr("展开侧栏", "Show sidebar") }, Some(crate::shortcuts::hint("workspace::ToggleSidebar", "⌘ + ⌥ + B")))
                .on_click(cx.listener(|w, _, _, cx| { let open = !w.sidebar_open; w.set_sidebar(open, cx); })))
            .into_any_element()
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.view == View::Settings && self.settings_page == Page::Sync && crate::cloud::Cloud::view(cx).sub.is_some() {
            crate::cloud::Cloud::set_view(cx, |v| v.sub = None);
            self.pref_menu = None;
            return cx.notify();
        }
        let back = match self.settings_from {
            View::Doc if self.editor.is_some() && self.current.is_some() => View::Doc,
            View::Folder if self.folder_current.is_some() => View::Folder,
            _ => View::Default,
        };
        if back == View::Doc {
            if let Some(b) = self.editor.as_ref().and_then(|e| e.read(cx).board_view()) { b.update(cx, |b, cx| { b.refocus = true; cx.notify() }); }
            self.refocus_editor = true;
        }
        self.show_view(back, cx);
    }

    pub(crate) fn render_settings(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.settings_page;
        let sync_sub = if page == Page::Sync { crate::cloud::Cloud::view(cx).sub } else { None };
        let body = match page {
            Page::General => self.general_page(cx),
            Page::Appearance => self.appearance_page(cx),
            Page::Editing => self.editing_page(cx),
            Page::Privacy => self.privacy_page(cx),
            Page::Shortcuts => self.shortcut_settings(cx),
            Page::Sync => self.sync_page(cx),
            Page::Agents => crate::agent_connect::page(&self.ai_settings, cx),
            Page::About => self.about_page(cx),
        };
        let title = sync_sub.map_or(page.title(), |s| s.title());
        let title_sz = (theme::ui_font() * 1.7).round();
        div().flex_1().min_w_0().h_full().flex().flex_col().text_color(Theme::text()).font_family(theme::ui_family())
            .child(div().relative().h(px(crate::app::HEADER_H)).flex_none().flex().items_center().title_bar()
                .when(self.tabs.corner.get(), |d| d.pl(px(theme::traffic_lights_w())).child(self.header_navigation(cx))))
            .child(div().id("settings-content").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.settings_scroll)
                .child(crate::design::scroll::bar_corners("settings-content", &self.settings_scroll, 0., crate::design::scroll::WINDOW_R))
                .child(div().w_full().flex().flex_col().items_center().px(px(32.)).pb(px(64.))
                    .child(div().w_full().max_w(px(COLUMN_W)).flex().flex_col().gap(px(28.))
                        .child(div().flex().items_center().gap(px(16.))
                            .child(div().flex_1().min_w_0().flex().items_center().gap(px(4.))
                                .when_some(sync_sub, |d, _| d.child(div().ml(px(-6.)).child(crate::design::Button::ghost("sync-back").icon("arrow-left").tip(tr("返回", "Back"), Some("Esc"))
                                    .relative().child(self.folder_page.track("sync-back"))
                                    .on_click(cx.listener(|w, _, window, cx| w.cloud_act(crate::cloud::ui::Act::Go(None), window, cx))))))
                                .child(div().flex_1().min_w_0().px(px(if sync_sub.is_some() { 0. } else { 4. })).text_size(px(title_sz)).line_height(px(title_sz + 6.)).font_weight(FontWeight::SEMIBOLD).child(title)))
                            .when(page == Page::Shortcuts, |d| d.child(self.shortcut_actions(cx))))
                        .child(body))))
            .into_any_element()
    }

    fn general_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs();
        let browsers = browsers();
        let links = if browsers.is_empty() {
            vec![]
        } else {
            let sel = browsers.iter().position(|b| *b == p.browser).map_or(0, |i| i + 1);
            let labels: Vec<&'static str> = std::iter::once(tr("系统默认", "Default")).chain(browsers.iter().copied()).collect();
            vec![row(tr("打开链接", "Open links"), desc(tr("点击链接时用哪个浏览器打开；网页搜索也用它。", "Which browser a link opens in; “Web search” uses it too.")), {
                self.select("browser", labels, sel, |w, i, cx| {
                    let app = crate::settings::browser_at(i);
                    w.set_pref(|p| p.browser = app.clone(), cx)
                }, cx)
            }).into_any_element()]
        };
        let g = crate::design::geo();
        div().w_full().flex().flex_col().gap(px(g.section_gap))
            .child(group("group-profile", Some(tr("你的资料", "Profile")), self.profile_rows(cx)))
            .child(self.note_folders_group(cx))
            .child(self.app_data_group(cx))
            .child(group("group-general", Some(tr("基本", "Basics")), [
                Some(row(tr("界面语言", "Interface language"), None, {
                    let anchor = self.lang_anchor.clone();
                    let current = p.lang();
                    popup_button("lang-picker", current.name(), self.lang_menu.is_some())
                        .child(canvas(move |b, _, _| anchor.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                        .relative()
                        .on_click(cx.listener(move |w, _, _, cx| { w.pref_menu = None; w.lang_menu = if w.lang_menu.is_some() { None } else { Some(current) }; cx.notify(); }))
                }).into_any_element()),
                Some(row(tr("启动时打开", "On launch"), desc(tr("上次阅读的文档，或文档文件夹。", "The document read last, or the documents folder.")),
                    segmented("pref-start", &[tr("上次文档", "Last document"), tr("文档文件夹", "Documents folder")], p.start_folder as usize,
                        |w, i, cx| w.set_pref(|p| p.start_folder = i == 1, cx), cx)).into_any_element()),
                Some(row(tr("点击文件夹名时展开", "Clicking a folder's name unfolds it"), desc(tr("关闭后，点文件夹名只打开文件夹页，点左侧箭头才展开或收起。", "Off, the name only opens the folder's page; its arrow unfolds and folds it.")),
                    switch("pref-folder-name-unfolds", p.folder_name_unfolds).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.folder_name_unfolds = !p.folder_name_unfolds, cx)))).into_any_element()),
                crate::tray::SUPPORTED.then(|| row(tr("关闭窗口后在系统托盘中继续运行", "Keep running in the system tray when windows close"), desc(tr("同步、检查更新照常进行；从托盘菜单或按 Ctrl+Q 退出。", "Sync and update checks go on; quit from the tray menu or with Ctrl+Q.")),
                    switch("pref-tray", p.close_to_tray).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.close_to_tray = !p.close_to_tray, cx)))).into_any_element()),
                crate::autostart::supported().then(|| row(tr("登录时启动 Oh My Notes", "Open Oh My Notes at login"),
                    desc(if cfg!(target_os = "macos") { tr("登录后在后台运行，不打开窗口。", "It runs in the background after you log in, with no window open.") }
                        else { tr("登录后在系统托盘中运行，不打开窗口。", "It runs in the system tray after you log in, with no window open.") }),
                    switch("pref-autostart", crate::autostart::enabled()).on_click(cx.listener(|w, _, _, cx| {
                        if let Err(e) = crate::autostart::set(!crate::autostart::enabled()) {
                            w.show_toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("无法更改登录时启动：{}", "Couldn't change opening at login: {}", e), cx);
                        }
                        cx.notify();
                    }))).into_any_element()),
            ].into_iter().flatten().collect()))
            .child(group("group-links", Some(tr("链接与搜索", "Links and search")), links.into_iter().chain([
                row(tr("网页搜索", "Web search"), desc(tr("选中文字后「网页搜索」用哪个网站。", "Which site “Web search” opens the selected text in.")), {
                    let sel = match p.search_engine.as_str() { "baidu" => 1, "bing" => 2, "duckduckgo" => 3, _ => 0 };
                    self.select("search-engine", vec!["Google", tr("百度", "Baidu"), "Bing", "DuckDuckGo"], sel,
                        |w, i, cx| w.set_pref(|p| p.search_engine = ["", "baidu", "bing", "duckduckgo"][i].into(), cx), cx)
                }).into_any_element(),
            ]).collect()))
            .into_any_element()
    }

    fn privacy_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs();
        let mut rows = vec![
            row(tr("自动下载网络图片", "Download web images"), desc(tr("关闭后不联网，网络图片显示为占位，点击单独加载。", "When off the app stays offline; web images show a placeholder you can click to load.")),
                switch("pref-remote", p.remote_images).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.remote_images = !p.remote_images, cx)))).into_any_element(),
        ];
        if crate::update::background_enabled_runtime() {
            rows.push(row(tr("自动更新", "Automatic updates"), desc(tr("自动在后台检查并下载新版本；更新完成后不会自动重启，需你手动点击重启。", "Automatically checks for and downloads new versions in the background; never restarts automatically until you click Restart.")),
                switch("pref-update", p.auto_update).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.auto_update = !p.auto_update, cx)))).into_any_element());
        }
        div().w_full().flex().flex_col().gap(px(crate::design::geo().section_gap))
            .child(group("group-privacy", None, rows))
            .child(self.proxy_group(cx))
            .into_any_element()
    }

    fn editing_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = prefs();
        let new_key = crate::shortcuts::hint("workspace::NewDoc", "⌘N");
        let vim_key = crate::shortcuts::hint("workspace::ToggleVim", "⌘ + Shift + J");
        let g = crate::design::geo();
        let cjk = tr("输入时在汉字和英文字母、数字之间自动加一个空格，代码、链接和公式里不加。已有的文字可用「编辑 › 整理本文空格」。", "While typing, adds a space between Chinese characters and Latin letters or digits, except in code, links and formulas. For existing text use Edit › Add Spaces Between Chinese and English.");
        div().w_full().flex().flex_col().gap(px(g.section_gap))
            .child(group("group-editing", None, vec![
                row(tr("退格键回到标题", "Backspace returns to title"), desc(tr("在正文开头按退格键时回到标题，第一段文字并入标题。关闭后光标留在正文。", "Backspace at the start of the body moves to the title, joining the first paragraph to it. When off the caret stays in the body.")),
                    switch("pref-backspace-title", p.backspace_to_title).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.backspace_to_title = !p.backspace_to_title, cx)))).into_any_element(),
                row(tr("中英文之间自动加空格", "Space between Chinese and English"), desc(cjk),
                    switch("pref-cjk-spacing", p.cjk_spacing).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.cjk_spacing = !p.cjk_spacing, cx)))).into_any_element(),
                row(tr("Markdown 快捷输入", "Markdown shortcuts"), desc(tr("输入 #、-、>、``` 加空格变成标题、列表、引用、代码块，**粗体**、`代码` 等变成对应样式。", "Typing #, -, >, ``` and a space makes a heading, list, quote or code block; **bold**, `code` and the like take their style.")),
                    switch("pref-md-shortcuts", p.md_shortcuts).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.md_shortcuts = !p.md_shortcuts, cx)))).into_any_element(),
                row(tr("自动配对括号和引号", "Auto-pair brackets and quotes"), desc(tr("输入左括号或引号时补上右边的；选中文字时输入，会把它括起来。", "Typing an opening bracket or quote adds the closing one; with text selected, it wraps the text.")),
                    switch("pref-auto-pair", p.auto_pair).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.auto_pair = !p.auto_pair, cx)))).into_any_element(),
                row(tr("智能标点", "Smart punctuation"), desc(tr("直引号变成弯引号，-- 变成破折号 —，... 变成省略号 …，代码里保持原样。", "Straight quotes become curly ones, -- an em dash —, ... an ellipsis …; code stays as typed.")),
                    switch("pref-smart-punct", p.smart_punct).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.smart_punct = !p.smart_punct, cx)))).into_any_element(),
                row(tr("输入算式得出结果", "Work out sums"), desc(tr("在算式后面输入 = 时补上结果，如 3.14*2.5+144^0.5=。支持加减乘除、乘方（开方写 ^0.5 或 √）和括号，代码里不算。", "Typing = after a sum adds its answer, as in 3.14*2.5+144^0.5=. Takes + - * /, powers (a root is ^0.5 or √) and brackets; not in code.")),
                    switch("pref-calc", p.calc).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.calc = !p.calc, cx)))).into_any_element(),
                row(tr("插入菜单样式", "Insert menu style"), desc(tr("输入「/」或点块左侧的「+」时，可插入的块按列表显示，或按类别分列平铺、一屏看全。平铺时接着输入文字仍是单列筛选结果。", "How the blocks you can insert show after “/” or the “+” beside a block: a list, or tiled in columns by kind, all at once. Typing to filter still gives one list.")),
                    segmented("pref-insert-menu", &[tr("列表", "List"), tr("平铺", "Tiles")], usize::from(p.insert_menu == "tiles"),
                        |w, i, cx| w.set_pref(|p| p.insert_menu = ["", "tiles"][i].into(), cx), cx)).into_any_element(),
                row(tr("Vim 编辑模式", "Vim mode"), Some(tr("在正文里使用 Vim 的按键：普通、插入和可视模式，按 Esc 回到普通模式。按 ⌘⇧J 随时开关。", "Use Vim keys in the document: Normal, Insert and Visual modes; Esc returns to Normal. ⌘⇧J turns it on and off.").replace("⌘⇧J", vim_key).into()),
                    switch("pref-vim", p.vim).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.vim = !p.vim, cx)))).into_any_element(),
            ].into_iter().chain(p.vim.then(|| {
                row(tr("自动切换输入法", "Switch input method automatically"), desc(tr("离开插入模式时切到英文输入，回到插入模式时切回来。", "Switches to English input outside Insert mode and back when you insert.")),
                    switch("pref-vim-ime", p.vim_ime).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.vim_ime = !p.vim_ime, cx)))).into_any_element()
            })).collect()))
            .child(group("group-new", Some(tr("新建", "New")), vec![
                row(tr("快捷新建默认类型", "Quick new (⌘N)").replace("⌘N", new_key), Some(tr("⌘N 新建时创建的类型；「记住上次」沿用你上次从新建菜单选的类型。", "What ⌘N creates; “Last used” repeats the type you last picked from the New menu.").replace("⌘N", new_key).into()), {
                    let sel = match p.new_default.as_str() { "doc" => 1, "markdown" => 2, _ => 0 };
                    self.select("quick-new", vec![tr("记住上次", "Last used"), tr("文档", "Document"), "Markdown"], sel,
                        |w, i, cx| w.set_pref(|p| p.new_default = ["", "doc", "markdown"][i].into(), cx), cx)
                }).into_any_element(),
            ]))
            .child(group("group-quick-notes", Some(tr("快速笔记", "Quick notes")), self.quick_notes(cx)))
            .child(group("group-code", Some(tr("代码块", "Code blocks")), vec![
                row(tr("代码块自动换行", "Wrap code blocks"), desc(tr("新建和粘贴的代码块把长行折到下一行显示，Markdown 文件里的代码块也是。单个代码块仍可在它的菜单里改。", "New and pasted code blocks show long lines wrapped, as do those in Markdown files. Each block can still change it from its menu.")),
                    switch("pref-code-wrap", p.effective_code_wrap()).on_click(cx.listener(|w, _, _, cx| w.set_pref(Preferences::toggle_code_wrap, cx)))).into_any_element(),
                row(tr("代码缩进", "Code indent"), desc(tr("在代码块里按 Tab 插入的内容。", "What Tab puts in a code block.")),
                    segmented("pref-code-indent", &[tr("4 个空格", "4 spaces"), tr("2 个空格", "2 spaces"), tr("制表符", "Tab")], match p.code_indent.as_str() { "2" => 1, "tab" => 2, _ => 0 },
                        |w, i, cx| w.set_pref(|p| p.code_indent = ["", "2", "tab"][i].into(), cx), cx)).into_any_element(),
            ]))
            .child(group("group-paste", Some(tr("粘贴", "Paste")), vec![
                row(tr("粘贴其他应用的内容", "Pasting from other apps"), desc(tr("从网页和其他应用复制的内容，保留标题、列表、粗体等格式，或只粘贴文字。从 Oh My Notes 复制的和图片照原样粘贴。", "Content copied from web pages and other apps keeps its headings, lists, bold and so on, or comes in as text only. Copies from Oh My Notes and pictures paste as they are.")),
                    segmented("pref-paste-plain", &[tr("保留格式", "Keep formatting"), tr("只粘贴文字", "Text only")], usize::from(p.paste_plain),
                        |w, i, cx| w.set_pref(|p| p.paste_plain = i == 1, cx), cx)).into_any_element(),
            ]))
            .when(crate::printing::SUPPORTED, |d| d.child(group("group-print", Some(tr("打印和 PDF", "Printing and PDF")), vec![
                row(tr("页码", "Page numbers"), desc(tr("打印和导出 PDF 时，在每页底部中间写上页码。", "Printed pages and exported PDFs have their number at the bottom centre.")),
                    switch("pref-page-numbers", p.page_numbers).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.page_numbers = !p.page_numbers, cx)))).into_any_element(),
            ])))
            .child(group("group-focus", Some(tr("专注写作", "Focused writing")), vec![
                row(tr("平滑光标", "Smooth caret"), desc(tr("光标移动时滑到新位置，不直接跳过去。系统开启“减弱动态效果”时不滑动。", "The caret slides to where it goes instead of jumping there. Not while the system is set to reduce motion.")),
                    switch("pref-smooth-caret", p.smooth_caret).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.smooth_caret = !p.smooth_caret, cx)))).into_any_element(),
                row(tr("打字机模式", "Typewriter mode"), desc(tr("正在输入的一行始终停在页面中间。", "The line you’re typing stays in the middle of the page.")),
                    switch("pref-typewriter", p.typewriter).on_click(cx.listener(|w, _, _, cx| w.set_typewriter(!typewriter(), false, cx)))).into_any_element(),
                row(tr("段落聚焦", "Paragraph focus"), desc(tr("正在写的段落保持清晰，其余变淡。", "The paragraph you’re writing stays clear; the rest fade.")),
                    switch("pref-paragraph-focus", p.paragraph_focus).on_click(cx.listener(|w, _, _, cx| w.set_paragraph_focus(!paragraph_focus(), false, cx)))).into_any_element(),
            ]))
            .child(group("group-images", Some(tr("图片", "Pictures")), vec![
                row(tr("插入图片的默认宽度", "Width of new pictures"), desc(tr("拖入、粘贴或选取的图片插入时的宽度。之后仍可拖动图片边缘调整；把图片拖到另一张图片的左右两侧，可以并排放在一行。", "How wide a dropped, pasted or picked picture comes in. You can still drag its edges later; drag a picture to the left or right of another to put them side by side.")), {
                    let sel = match p.image_width.as_str() { "25" => 1, "half" | "50" => 2, "75" => 3, "fit" | "100" => 4, _ => 0 };
                    self.select("image-width", vec![tr("原始大小", "Original size"), tr("页宽的 25%", "25% of the page"), tr("页宽的 50%", "50% of the page"), tr("页宽的 75%", "75% of the page"), tr("页宽的 100%", "100% of the page")], sel,
                        |w, i, cx| w.set_pref(|p| p.image_width = ["", "25", "half", "75", "fit"][i].into(), cx), cx)
                }).into_any_element(),
                row(tr("插入图片的对齐方式", "Alignment of new pictures"), desc(tr("拖入、粘贴或选取的图片插入时的位置。之后仍可在图片工具条上改。", "Where a dropped, pasted or picked picture sits. You can still change it from the picture's toolbar.")),
                    segmented("pref-image-align", &[tr("居中", "Center"), tr("靠左", "Left")], usize::from(p.image_align == "left"),
                        |w, i, cx| w.set_pref(|p| p.image_align = if i == 1 { "left".into() } else { String::new() }, cx), cx)).into_any_element(),
            ]))
            .child(group("group-comments", Some(tr("评论", "Comments")), vec![
                row(tr("评论栏", "Comments pane"), desc(tr("需要时打开：文档不再自动展开评论栏，点顶栏的评论按钮打开；鼠标停在评论的文字上可以快速查看。", "When needed: documents don’t open the pane on their own; the Comments button in the top bar opens it. Rest the pointer on commented text for a quick look.")),
                    segmented("pref-comment-pane", &[tr("始终显示", "Always"), tr("需要时打开", "When needed")], usize::from(p.comment_pane == "demand"),
                        |w, i, cx| w.set_pref(|p| p.comment_pane = if i == 1 { "demand".into() } else { String::new() }, cx), cx)).into_any_element(),
            ]))
            .child(group("group-history", Some(tr("版本历史", "Version history")), self.history_rows(cx)))
            .child(self.spelling_group(cx))
            .into_any_element()
    }

    fn font_row(&self, target: FontTarget, title: &'static str, about: &'static str, cx: &mut Context<Self>) -> Div {
        let family = target.current();
        let description = if family.is_empty() || crate::fonts::installed(&family, cx) {
            desc(about)
        } else if let Some(e) = crate::font_downloads::by_family(&family) {
            Some(if crate::font_downloads::pending(&e.id) { tr("正在载入这个字体…", "Loading that font…").into() }
                else { tr("这个字体还没下载（或已被删除），暂时用默认字体显示。打开列表可以重新下载。", "That font isn't downloaded (or was deleted); the default face stands in. Open the list to download it again.").into() })
        } else {
            Some(tr("这个字体没有安装，暂时用默认字体显示。", "That font isn't installed; the default face stands in for now.").into())
        };
        row(title, description, {
            let anchors = self.font_anchors.clone();
            let key = target.key();
            let label: SharedString = if family.is_empty() { target.reset_label().into() }
                else { crate::font_downloads::by_family(&family).map_or_else(|| family.clone(), |e| e.name().to_string()).into() };
            let open = self.font_menu.as_ref().is_some_and(|m| m.target == target);
            popup_button(format!("{}-font-picker", target.key()), label, open)
                .child(canvas(move |b, _, _| { anchors.borrow_mut().insert(key, b); }, |_, _, _, _| {}).absolute().inset_0())
                .children(crate::devtools::anchor_probe(format!("{}-font-picker", target.key())))
                .relative()
                .on_click(cx.listener(move |w, _, window, cx| w.toggle_font_menu(target, window, cx)))
        })
    }

    fn appearance_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = prefs().theme_id();
        let list = themes::themes();
        let sel = list.iter().find(|t| t.id == current).or_else(|| list.first());
        let (open_id, sel_name, warnings) = match sel {
            Some(t) => (t.id.clone(), t.name().to_string(), t.warnings.clone()),
            None => ("craft".into(), "Craft".into(), vec![]),
        };
        drop(list);
        let errors = themes::errors();
        let anchor = self.theme_anchor.clone();
        let picker = popup_button("theme-picker", sel_name, self.theme_menu.is_some())
            .child(canvas(move |b, _, _| anchor.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
            .relative()
            .on_click(cx.listener(move |w, _, _, cx| {
                if w.theme_menu.is_none() && !themes::all_loaded() {
                    themes::load(&prefs().theme_id(), true, || cx.text_system().all_font_names());
                }
                w.theme_menu = if w.theme_menu.is_some() { None } else { Some(open_id.clone()) };
                cx.notify();
            }));
        let shown = { let list = themes::themes(); list.iter().find(|t| t.id == current).or_else(|| list.first()).map(|t| sample_page(t, PAGE_S)) };
        let sample = div().w_full().h(px(640.)).children(shown);
        div().w_full().flex().flex_col().gap(px(crate::design::geo().section_gap))
            .child(div().w_full().flex().flex_col().gap(px(crate::design::geo().section_gap))
                .child(group("group-appearance", None, [
                    Some(row(tr("外观", "Appearance"), None, {
                        let at = match prefs().appearance.as_str() { "light" => 1, "dark" => 2, _ => 0 };
                        segmented("appearance", &[tr("跟随系统", "System"), tr("浅色", "Light"), tr("深色", "Dark")], at,
                            |w, i, cx| w.set_pref(|p| p.appearance = ["", "light", "dark"][i].into(), cx), cx)
                    }).into_any_element()),
                    Some(self.workbench_atmosphere_row(cx).into_any_element()),
                    Some(row(tr("动画", "Animation"), Some(tr("克制：切换即时，只有拖拽带动画。丰富：侧栏开合、展开收起、选中和悬停也带动画。", "Low: switching is instant, only dragging animates. High: showing the sidebar, folding, selection and hover animate too.").into()),
                        segmented("motion", &[tr("克制", "Low"), tr("丰富", "High")], usize::from(prefs().motion == "high"),
                            |w, i, cx| w.set_pref(|p| p.motion = ["", "high"][i].into(), cx), cx)).into_any_element()),
                    crate::emoji_style::available().then(|| row(tr("表情样式", "Emoji style"), Some(tr("Fluent：最常用的表情在 macOS 和 Windows 上画得一样，其余仍用系统的。", "Fluent: the most used emoji look the same on macOS and Windows; the rest stay the system's.").into()),
                        segmented("emoji-style", &["Fluent", tr("系统", "System")], usize::from(prefs().emoji_style == "system"),
                            |w, i, cx| { w.set_pref(|p| p.emoji_style = ["", "system"][i].into(), cx); crate::emoji_style::apply(cx); cx.refresh_windows(); }, cx)).into_any_element()),
                    Some(self.glass_opacity_row(cx).into_any_element()),
                    Some(self.glass_whole_app_row(cx).into_any_element()),
                ].into_iter().flatten().collect()))
                .child(group("group-interface", Some(tr("界面", "Interface")), vec![
                    self.font_row(FontTarget::Ui, tr("界面字体", "Interface font"),
                        tr("侧栏、菜单和设置页用这个字体；文档用下面的「文档字体」。", "The sidebar, menus and settings use it; the note has its own below."), cx).into_any_element(),
                    row(tr("界面字号", "Interface size"), None, {
                        let sel = match prefs().ui_font.as_str() { "small" => 0, "large" => 2, _ => 1 };
                        segmented("ui-font", &[tr("小", "Small"), tr("标准", "Default"), tr("大", "Large")], sel,
                            |w, i, cx| w.set_pref(|p| p.ui_font = ["small", "", "large"][i].into(), cx), cx)
                    }).into_any_element(),
                    row(tr("侧栏间距", "Sidebar density"), desc(tr("调整侧栏列表行的纵向间距与留白。", "Adjust vertical spacing and breathing room in the sidebar.")), {
                        let sel = match prefs().sidebar_density.as_str() { "compact" => 0, "comfortable" => 2, _ => 1 };
                        segmented("sidebar-density", &[tr("紧凑", "Compact"), tr("标准", "Standard"), tr("舒适", "Comfortable")], sel,
                            |w, i, cx| w.set_pref(|p| p.sidebar_density = ["compact", "", "comfortable"][i].into(), cx), cx)
                    }).into_any_element(),
                ]))
                .child(group("group-document", Some(tr("文档", "Document")), {
                    let p_outline = prefs();
                    let mut rows = vec![
                    self.font_row(FontTarget::Doc, tr("文档字体", "Document font"),
                        tr("正文和标题用这个字体；代码用下面的「代码字体」。", "Body text and headings use it; code has its own below."), cx).into_any_element(),
                    self.font_row(FontTarget::Code, tr("代码字体", "Code font"),
                        tr("行内代码和代码块用这个字体，建议选等宽字体。", "Inline code and code blocks use it; a monospace face suits best."), cx).into_any_element(),
                    row(tr("正文字号", "Text size"), None, {
                        let body = themes::active().num("page.size");
                        let pref = prefs().doc_size.clone();
                        let pt = themes::doc_size_pt(&pref, body);
                        let preset = themes::DOC_PRESETS.iter().position(|n| themes::doc_size_pt(n, body) == pt);
                        let custom = DOC_CUSTOM.with(|c| c.get()) || preset.is_none();
                        let sel = if custom { 4 } else { preset.unwrap_or(1) };
                        let step = move |d: f32| move |w: &mut Workspace, _: &ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
                            let next = (pt + d).clamp(themes::DOC_MIN, themes::DOC_MAX);
                            if next != pt { w.set_doc_size_soon(format!("{next}"), cx) }
                        };
                        div().flex_none().max_w_full().flex().flex_col().items_end().gap(px(10.))
                            .child(segmented("doc-size", &[tr("小", "Small"), tr("标准", "Default"), tr("大", "Large"), tr("特大", "Extra large"), tr("自定义", "Custom")], sel,
                                move |w, i, cx| {
                                    DOC_CUSTOM.with(|c| c.set(i == 4));
                                    w.set_pref(|p| p.doc_size = if i == 4 { format!("{pt}") } else { themes::DOC_PRESETS[i].into() }, cx)
                                }, cx))
                            .when(custom, |d| d.child(div().flex_none().flex().items_center().gap(px(12.))
                                .child(button("doc-size-minus", "−").on_click(cx.listener(step(-1.))))
                                .child(div().w(px(56.)).flex().items_center().justify_center().text_size(px(settings_primary_px())).text_color(Theme::text()).child(format!("{pt} pt")))
                                .child(button("doc-size-plus", "+").on_click(cx.listener(step(1.))))))
                    }).into_any_element(),
                    row(tr("行高", "Line height"), desc(tr("正文行与行之间的距离，所有文档统一生效。", "Space between lines of body text, in every note.")), {
                        let st = themes::active();
                        let pref = prefs().line_height.clone();
                        let theme_f = st.num("page.line") / st.num("page.size").max(1.);
                        let f = themes::line_factor(&pref).unwrap_or((theme_f * 10.).round() / 10.);
                        let preset = themes::LINE_PRESETS.iter().position(|n| *n == pref.trim());
                        let custom = LINE_CUSTOM.with(|c| c.get()) || preset.is_none();
                        let sel = if custom { 3 } else { preset.unwrap_or(1) };
                        let step = move |d: f32| move |w: &mut Workspace, _: &ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
                            let next = ((f + d) * 10.).round() / 10.;
                            let next = next.clamp(themes::LINE_MIN, themes::LINE_MAX);
                            if next != f { w.set_pref(|p| p.line_height = format!("{next}"), cx) }
                        };
                        div().flex_none().max_w_full().flex().flex_col().items_end().gap(px(10.))
                            .child(segmented("line-height", &[tr("紧凑", "Compact"), tr("标准", "Default"), tr("宽松", "Relaxed"), tr("自定义", "Custom")], sel,
                                move |w, i, cx| {
                                    LINE_CUSTOM.with(|c| c.set(i == 3));
                                    w.set_pref(|p| p.line_height = if i == 3 { format!("{f}") } else { themes::LINE_PRESETS[i].into() }, cx)
                                }, cx))
                            .when(custom, |d| d.child(div().flex_none().flex().items_center().gap(px(12.))
                                .child(button("line-height-minus", "−").on_click(cx.listener(step(-0.1))))
                                .child(div().w(px(56.)).flex().items_center().justify_center().text_size(px(settings_primary_px())).text_color(Theme::text()).child(format!("{f:.1}")))
                                .child(button("line-height-plus", "+").on_click(cx.listener(step(0.1))))))
                    }).into_any_element(),
                    row(tr("段间距", "Paragraph spacing"), desc(tr("段落、列表项之间的距离，所有文档统一生效。", "Space between paragraphs and list items, in every note.")), {
                        let st = themes::active();
                        let pref = prefs().para_gap.clone();
                        let body = themes::doc_len(st.num("page.size"));
                        let g = themes::gap_for(&pref, st.num("p.gap"), body);
                        let preset = themes::GAP_PRESETS.iter().position(|n| *n == pref.trim());
                        let custom = GAP_CUSTOM.with(|c| c.get()) || preset.is_none();
                        let sel = if custom { 3 } else { preset.unwrap_or(1) };
                        let step = move |d: f32| move |w: &mut Workspace, _: &ClickEvent, _: &mut Window, cx: &mut Context<Workspace>| {
                            let next = (g + d).clamp(themes::GAP_MIN, themes::GAP_MAX);
                            if next != g { w.set_pref(|p| p.para_gap = format!("{next}"), cx) }
                        };
                        div().flex_none().max_w_full().flex().flex_col().items_end().gap(px(10.))
                            .child(segmented("para-gap", &[tr("紧凑", "Compact"), tr("标准", "Default"), tr("宽松", "Relaxed"), tr("自定义", "Custom")], sel,
                                move |w, i, cx| {
                                    GAP_CUSTOM.with(|c| c.set(i == 3));
                                    w.set_pref(|p| p.para_gap = if i == 3 { format!("{g}") } else { themes::GAP_PRESETS[i].into() }, cx)
                                }, cx))
                            .when(custom, |d| d.child(div().flex_none().flex().items_center().gap(px(12.))
                                .child(button("para-gap-minus", "−").on_click(cx.listener(step(-2.))))
                                .child(div().w(px(56.)).flex().items_center().justify_center().text_size(px(settings_primary_px())).text_color(Theme::text()).child(format!("{g} pt")))
                                .child(button("para-gap-plus", "+").on_click(cx.listener(step(2.))))))
                    }).into_any_element(),
                    row(tr("默认页宽", "Default page width"), desc(tr("文档的正文宽度。在单篇文档的「…」菜单里选过页宽的，按它自己的。", "How wide a note's text runs. A note given its own width in its ··· menu keeps it.")), {
                        let sel = page_width_of(&prefs().page_width) as usize;
                        segmented("page-width", &[tr("标准", "Standard"), tr("较宽", "Wide"), tr("全宽", "Full width")], sel,
                            |w, i, cx| w.set_pref(|p| p.page_width = ["", "wide", "full"][i].into(), cx), cx)
                    }).into_any_element(),
                    row(tr("标题", "Title"), desc(tr("文档顶部的大标题。隐藏后只在光标移到标题时显示，标题和文件名不受影响。", "The large title at the top of a note. When hidden it shows only while the caret is in it; the title and file name stay.")), {
                        let sel = title_mode_of(&prefs().title_size) as usize;
                        segmented("title-size", &[tr("标准", "Default"), tr("小", "Small"), tr("隐藏", "Hidden")], sel,
                            |w, i, cx| w.set_pref(|p| p.title_size = ["", "small", "hidden"][i].into(), cx), cx)
                    }).into_any_element(),
                    row(tr("文档信息", "Document info"), desc(tr("在标题下方显示创建时间和最近修改时间。", "Shows when a note was created and last modified, under its title.")),
                        switch("pref-doc-info", prefs().doc_info).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.doc_info = !p.doc_info, cx)))).into_any_element(),
                    row(tr("文档属性", "Document properties"), desc(tr("在标题下方显示文档的属性，可以从标题的「添加属性」添加。关闭后属性仍保留在文件里。", "Shows a note's properties under its title; add them from Add property by the title. Off, they stay in the file.")),
                        switch("pref-doc-props", prefs().doc_props).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.doc_props = !p.doc_props, cx)))).into_any_element(),
                    row(tr("文档大纲", "Outline"), desc(tr("在正文旁显示标题目录。", "Shows the headings beside the text.")), {
                        let sel = if p_outline.hide_outline { 2 } else { usize::from(p_outline.outline_right) };
                        segmented("pref-outline", &[tr("左侧", "Left"), tr("右侧", "Right"), tr("关闭", "Off")], sel,
                            |w, i, cx| w.set_pref(|p| { p.hide_outline = i == 2; if i < 2 { p.outline_right = i == 1 } }, cx), cx)
                    }).into_any_element(),
                    ];
                    if !p_outline.hide_outline {
                        rows.push(row(tr("大纲默认状态", "Default outline state"), desc(tr("打开文档时目录大纲的默认展开状态；「记住上次」会沿用你上次展开或收起的设置。", "Whether the outline opens expanded or collapsed; “Last used” remembers your last choice.")), {
                            let sel = outline_mode_of(&p_outline.outline_mode) as usize;
                            segmented("pref-outline-mode", &[tr("记住上次", "Last used"), tr("默认展开", "Expanded"), tr("默认收起", "Collapsed")], sel,
                                |w, i, cx| w.set_pref(|p| p.outline_mode = ["", "open", "closed"][i].into(), cx), cx)
                        }).into_any_element());
                    }
                    rows.extend([
                    row(tr("文档主题", "Document theme"), None, picker).into_any_element(),
                    self.paper_preset_row(cx).into_any_element(),
                    sample.into_any_element(),
                    ]);
                    rows
                }))
                .children(errors.into_iter().chain(warnings.into_iter().take(8).map(|w| format!("{}：{w}", tr("未生效", "Ignored")))).map(|e| div().px(px(4.)).text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 6.)).text_color(Theme::danger()).child(e)))
                )
            .into_any_element()
    }

    pub(crate) fn set_history_retention_days(&mut self, days: u32, cx: &mut Context<Self>) {
        if let Err(e) = self.store.set_history_retention_days(days) {
            self.show_toast_kind(crate::editor_ui::ToastKind::Error, &e.to_string(), cx);
            return;
        }
        self.history_retention_days = days;
        let me = cx.entity().entity_id();
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()) {
            let _ = handle.update(cx, |ws, _, cx| {
                if cx.entity().entity_id() != me {
                    ws.history_retention_days = days;
                    cx.notify();
                }
            });
        }
        cx.notify();
    }

    pub(crate) fn local_folders(&self, cx: &mut Context<Self>) -> crate::cloud::ui::page::Local {
        let short = |root: &std::path::Path| if cfg!(target_os = "windows") { root.display().to_string() } else {
            dirs::home_dir().and_then(|h| root.strip_prefix(h).ok().map(|r| format!("~/{}", r.display()))).unwrap_or_else(|| root.display().to_string())
        };
        let mut drives = std::collections::HashMap::new();
        let rows = self.store.top_folders().into_iter().map(|(key, _, path, error)| {
            if let Some(d) = fdl_core::store::sync_drive(&path) { drives.insert(key.clone(), d); }
            let place = match &error { Some(e) => format!("{} · {}", short(&path), diagnostic(e)), None => short(&path) };
            (key, place)
        }).collect();
        let g = crate::design::geo();
        let add = div().w_full().px(px(g.item_px - 8.)).py(px(g.item_py - 6.)).flex()
            .child(Button::ghost("open-folder").icon("plus").label(tr("添加空间", "Add Space"))
                .tip(tr("原位使用电脑上的文件夹，直接编辑里面的文件，显示在侧栏里；要新的文件夹，在选择窗口里新建。", "Uses a folder on your computer where it is, editing its files directly, and shows it in the sidebar; for a new one, make it in the picker."), None)
                .on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx))))
            .into_any_element();
        let under = self.mirror_rows(cx);
        crate::cloud::ui::page::Local { rows, add, drives, under }
    }

    pub(crate) fn open_mirror(&mut self, key: &str, cx: &mut Context<Self>) {
        self.open_mirror_form(key, cx);
    }

    pub(crate) fn check_unused(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let (live, outside) = self.sweep_inputs(cx);
        cx.spawn(async move |this, cx| {
            let at = root.clone();
            let sweep = cx.background_executor().spawn(async move { crate::store::Store::unused_assets_at(at, live, outside) }).await;
            let _ = this.update(cx, |w, cx| match sweep {
                Ok(files) if files.is_empty() => w.show_toast_kind(ui::ToastKind::Info, crate::settings::text("资源都在使用中"), cx),
                Ok(files) => { w.confirm = Some(crate::app::Confirm::RemoveUnused(root, files)); cx.notify(); }
                Err(e) => w.sweep_failed(&e, cx),
            });
        }).detach();
    }

    fn quick_notes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![];
        let open: Vec<(String, String)> = self.store.top_folders().into_iter().filter(|r| r.3.is_none()).map(|r| (r.0, r.1)).collect();
        if open.len() > 1 {
            let at = self.store.quick_note_folder().and_then(|k| open.iter().position(|r| r.0 == k)).unwrap_or(0);
            let keys: Vec<String> = open.iter().map(|r| r.0.clone()).collect();
            rows.push(row(tr("快速笔记保存到", "Quick notes go to"), desc(tr("「新建笔记窗口」和全局快捷键记下的笔记放在这个文件夹里。", "Notes from New Note Window and the global shortcut are saved in this folder.")),
                self.select("quick-note-folder", open.into_iter().map(|r| r.1).collect(), at, move |w, i, cx| { let k = keys[i].clone(); w.set_pref(|p| p.quick_note_folder = k, cx) }, cx)).into_any_element());
        }
        let field = |id: &'static str, f: &Entity<TextField>| Field::new(id).sized(FieldSize::Sm).w(px(200.)).child(div().flex_1().min_w_0().child(f.clone()));
        let drop_empty = prefs().quick_note_drop_empty;
        rows.extend([
            row(tr("子文件夹", "Subfolder"), desc(tr("放在快速笔记文件夹里的哪个文件夹，用 / 分隔，没有就新建。也可以用下面的日期代码。", "Where in the quick notes folder they go, separated by /; missing folders are made. The date codes below work here too.")),
                field("quick-note-path", &self.quick_path_field)).into_any_element(),
            row(tr("名称格式", "Name format"), desc(tr("新快速笔记的标题：YYYY 年、MM 月、DD 日、HH 时、mm 分、ss 秒，方括号里的文字原样保留。留空则不命名。", "The title a new quick note gets: YYYY year, MM month, DD day, HH hour, mm minute, ss second; text in [brackets] stays as written. Empty: untitled.")),
                field("quick-note-name", &self.quick_name_field)).into_any_element(),
            row(tr("关闭时删除空白笔记", "Remove empty notes on close"), desc(tr("什么都没写就关掉的快速笔记移到回收站。", "A quick note closed with nothing written in it goes to the Trash.")),
                switch("pref-quick-drop-empty", drop_empty).on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.quick_note_drop_empty = !p.quick_note_drop_empty, cx)))).into_any_element(),
        ]);
        rows
    }

    fn history_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.store.keeps_history();
        let mut rows = vec![row(tr("保存本机历史版本", "Keep versions on this computer"),
            desc(tr("每篇文档的旧版本存在文件夹的 .ohmynote 里。云同步的历史版本另外保存，不受影响。", "Each document's earlier versions are kept in its folder's .ohmynote. Cloud sync keeps its own history, which this doesn't change.")),
            switch("pref-local-history", on).on_click(cx.listener(move |w, _, window, cx| {
                if on { w.confirm = Some(crate::app::Confirm::HistoryOff); cx.notify() } else { w.set_keeps_history(true, window, cx) }
            }))).into_any_element()];
        if on {
            let mut opts: Vec<u32> = fdl_core::versions::RETENTION_CHOICES.to_vec();
            if !opts.contains(&self.history_retention_days) {
                opts.push(self.history_retention_days);
            }
            let selected = opts.iter().position(|&d| d == self.history_retention_days).unwrap_or(0);
            let labels: Vec<String> = opts.iter().map(|&d| history_retention_label(d)).collect();
            let pick = opts.clone();
            rows.push(row(
                tr("历史记录保存时长", "Version history retention"),
                desc(tr("默认保存自文档创建起的所有历史记录（无时长限制），不可手动删除或清除历史记录以防无法回滚；可在此设置自动清理超出时长的早期记录。", "By default, all version history since document creation is kept with no time limit, and history records cannot be manually deleted or cleared to prevent losing rollback points. Choose a duration here to automatically clean up older versions.")),
                self.select("history-retention", labels, selected, move |w, i, cx| {
                    if let Some(&days) = pick.get(i) {
                        w.set_history_retention_days(days, cx);
                    }
                }, cx),
            ).into_any_element());
        }
        rows
    }

    pub(crate) fn set_keeps_history(&mut self, on: bool, _window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.store.set_keeps_history(on) { self.show_toast_kind(crate::editor_ui::ToastKind::Error, &e.to_string(), cx); }
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()) { let _ = handle.update(cx, |_, _, cx| cx.notify()); }
        cx.notify();
    }

    fn about_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let app_sz = (theme::ui_font() * 1.54).round();
        let mut update_rows = vec![update_row(cx).into_any_element()];
        if crate::update::background_enabled_runtime() {
            update_rows.push(row(
                tr("自动更新", "Automatic updates"),
                desc(tr("自动在后台检查并下载新版本；更新完成后不会自动重启，需你手动点击重启。", "Automatically checks for and downloads new versions in the background; never restarts automatically until you click Restart.")),
                switch("pref-about-auto-update", prefs().auto_update)
                    .on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.auto_update = !p.auto_update, cx))),
            ).into_any_element());
        }
        div().w_full().flex().flex_col().gap(px(crate::design::geo().section_gap)).child(div().w_full().pt(px(24.)).flex().flex_col().items_center().gap(px(10.))
            .child(img(about_icon()).size(px(88.)))
            .child(div().text_size(px(app_sz)).line_height(px(app_sz + 6.)).font_weight(FontWeight::SEMIBOLD).child("Oh My Notes"))
            .child(div().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).text_color(Theme::text_caption()).child(format!("{} {}", tr("版本", "Version"), env!("CARGO_PKG_VERSION")))))
            .child(group("group-update", None, update_rows))
            .child(group("group-guide", None, vec![row(tr("开始指南", "Getting started"), desc(tr("把这个版本的开始指南放进一个新文件夹，已有的指南和文档不变。", "Puts this version’s guide in a new folder; your existing guides and documents stay as they are.")),
                button("import-guide", tr("重新导入", "Re-import")).on_click(cx.listener(|w, _, window, cx| w.import_guides(window, cx)))).into_any_element()]))
            .child(group("group-repo", None, vec![
                row(tr("项目主页", "Project page"), Some(crate::update::REPO_URL.trim_start_matches("https://").into()),
                    button("open-repo", tr("打开", "Open")).on_click(|_, _, cx| { crate::editor::open_link(cx, crate::update::REPO_URL); })).into_any_element(),
                row(tr("版本发布", "Releases"), Some(crate::update::RELEASES_URL.trim_start_matches("https://").into()),
                    button("open-releases", tr("打开", "Open")).on_click(|_, _, cx| { crate::editor::open_link(cx, crate::update::RELEASES_URL); })).into_any_element()]))
            .into_any_element()
    }
}

pub(crate) fn history_retention_label(days: u32) -> String {
    if days == 0 {
        tr("永久保留", "Keep forever").to_string()
    } else {
        crate::localized_count!(days, "{} 天", "{} day", "{} days", days)
    }
}

pub(crate) fn update_pill(cx: &mut Context<Workspace>) -> Option<AnyElement> {
    use crate::design::{color, Spinner};
    use crate::update::State;
    let state = crate::update::state(cx);
    let tip = match &state {
        State::Ready(m, _) => crate::localized_format!("重启以升级到 {}", "Restart to update to {}", m.version),
        State::Installing(m) => crate::localized_format!("Oh My Notes 退出后安装 {}", "{} installs when Oh My Notes quits", m.version),
        _ => return None,
    };
    let busy = matches!(state, State::Installing(_));
    let disc = div().size(px(20.)).flex_none().rounded_full().flex().items_center().justify_center().bg(color::success())
        .when(busy, |d| d.opacity(0.6).child(Spinner::new(14.).color(color::success_foreground()).id("update-busy")))
        .when(!busy, |d| d.child(crate::ui::icon("update-arrow", 12., color::success_foreground())));
    Some(div().id("update-pill").no_drag().size(px(crate::app::HEADER_ACTIONS_H)).flex_none().flex().items_center().justify_center()
        .when(!busy, |d| d.cursor_control().hover(|s| s.opacity(0.9)))
        .child(disc)
        .children(crate::devtools::anchor_probe("update-pill"))
        .tip(&tip, None)
        .on_click(move |_, _, cx| if let State::Ready(..) = &state { crate::update::install(cx) })
        .into_any_element())
}

fn update_available_detail(m: &crate::update::Manifest) -> Option<SharedString> {
    if !m.is_github_release() { return None }
    match (m.asset_name.trim(), m.release_notes_preview()) {
        ("", None) => Some(m.url.trim_start_matches("https://").to_string().into()),
        (asset, None) => Some(asset.to_string().into()),
        ("", Some(notes)) => Some(notes.to_string().into()),
        (asset, Some(notes)) => Some(format!("{asset}\n{notes}").into()),
    }
}

fn update_row(cx: &mut Context<Workspace>) -> Div {
    use crate::update::State;
    let state = crate::update::state(cx);
    let (title, detail): (SharedString, Option<SharedString>) = match &state {
        State::Idle => (tr("软件更新", "Software update").into(), None),
        State::Unsupported => (tr("软件更新", "Software update").into(), desc(tr("这个版本不能自动更新，请从网站下载新版本。", "This copy cannot update itself. Download new versions from the website."))),
        State::Checking => (tr("正在检查更新…", "Checking for updates…").into(), None),
        State::Current => (tr("已是最新版本", "Oh My Notes is up to date").into(), None),
        State::Available(m) => (crate::localized_format!("新版本 {} 可用", "Version {} is available", m.version).into(), update_available_detail(m)),
        State::Downloading(m) => (crate::localized_format!("正在后台下载 {}（{:.0}%）", "Downloading {} in the background ({:.0}%)", m.version, crate::update::progress(m) * 100.).into(), desc(tr("下载完成后会提示你重启。", "Oh My Notes asks you to restart once it has downloaded."))),
        State::Ready(m, _) => (crate::localized_format!("{} 已准备好", "{} is ready to install", m.version).into(), desc(tr("更新已下载完成，不会自动重启；点击「重启以更新」后会先保存文档并完成更新。", "The update is ready and will not restart automatically; click Restart to Update to save open documents and finish."))),
        State::Installing(m) => (crate::localized_format!("{} 将在退出后安装", "{} installs when Oh My Notes quits", m.version).into(), None),
        State::Failed(e) => (tr("更新失败", "Update failed").into(), Some(e.clone().into())),
    };
    let control = match &state {
        State::Checking | State::Downloading(_) | State::Installing(_) => None,
        State::Available(m) => {
            let mut actions = div().flex().items_center().gap(px(8.));
            if m.has_direct_asset() {
                let page = m.release_page_url().to_string();
                actions = actions.child(button("update-release-page", tr("版本发布", "Releases")).on_click(move |_, _, cx| { crate::editor::open_link(cx, &page); }));
            }
            let dl_label = if m.can_self_update() { tr("下载更新", "Download") } else { tr("前往下载", "Open Releases") };
            actions = actions.child(button("update-download", dl_label).on_click(|_, _, cx| crate::update::download(cx)));
            Some(actions.into_any_element())
        }
        State::Ready(..) => Some(button("update-install", tr("重启以更新", "Restart to Update")).on_click(|_, _, cx| crate::update::install(cx)).into_any_element()),
        _ => Some(button("update-check", tr("检查更新", "Check Now")).on_click(|_, _, cx| crate::update::check(true, cx)).into_any_element()),
    };
    row(title, detail, div().children(control))
}

pub(crate) fn about_icon() -> ImageSource {
    const PATH: &str = "branding/app-icon-352.png";
    static ICON: LazyLock<Option<Arc<RenderImage>>> = LazyLock::new(|| {
        let bytes = crate::assets::get(PATH)?;
        let mut buf = image::imageops::resize(&image::load_from_memory(bytes).ok()?.into_rgba8(), 176, 176, image::imageops::FilterType::Lanczos3);
        for px in buf.pixels_mut() {
            px.0.swap(0, 2);
        }
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
    });
    match &*ICON { Some(icon) => icon.clone().into(), None => PATH.into() }
}

pub fn label(text: impl AsRef<str>) -> String { translate(text.as_ref(), lang()).to_string() }

pub fn text(text: &str) -> &str { translate(text, lang()) }

pub(crate) fn translate(text: &str, lang: Lang) -> &str {
    match lang { Lang::Zh | Lang::En => localize(text, lang == Lang::En), l => crate::l10n::get(l, text).unwrap_or_else(|| localize(text, true)) }
}

pub(crate) fn localize(text: &str, english: bool) -> &str {
    if !english { return text; }
    match text {
        "我的文档" => "My documents",
        "置顶" => "Pinned",
        "收藏" => "Favorites",
        "设置" => "Settings",
        "新建" => "New",
        "新建文档" => "New document",
        "搜索" => "Search",
        "搜索文档…" => "Search documents…",
        "搜索文档..." => "Search documents...",
        "最近访问" => "Recently visited",
        "最近访问时间" => "Last visited",
        "最近修改时间" => "Last modified",
        "创建时间" => "Date created",
        "修改时间" => "Date modified",
        "文档名称" => "Document name",
        "名称" => "Name",
        "回收站" => "Trash",
        "存储管理" => "Storage",
        "更多" => "More",
        "返回" => "Back",
        "取消" => "Cancel",
        "确定" => "OK",
        "删除" => "Delete",
        "移到回收站" => "Move to trash",
        "恢复" => "Restore",
        "清空回收站" => "Empty trash",
        "永久删除" => "Delete permanently",
        "彻底删除" => "Delete permanently",
        "重命名" => "Rename",
        "创建副本" => "Duplicate",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "剪切" => "Cut",
        "全选" => "Select all",
        "导入" => "Import",
        "导出" => "Export",
        "下载" => "Download",
        "移动到" => "Move to",
        "取消置顶" => "Unpin",
        "文档信息" => "Document information",
        "快捷键" => "Keyboard shortcuts",
        "最近浏览" => "Recently viewed",
        "所有文档" => "All documents",
        "按名称" => "By name",
        "上次浏览" => "Last viewed",
        "创建" => "Created",
        "修改" => "Modified",
        "访问" => "Visited",
        "文档标题" => "Document title",
        "暂无文档" => "No documents yet",
        "没有找到相关文档" => "No documents found",
        "左对齐" => "Align left",
        "居中对齐" => "Align center",
        "右对齐" => "Align right",
        "两端对齐" => "Justify",
        "正文" => "Text",
        "一级标题" => "Heading 1",
        "二级标题" => "Heading 2",
        "三级标题" => "Heading 3",
        "四级标题" => "Heading 4",
        "五级标题" => "Heading 5",
        "六级标题" => "Heading 6",
        "加粗" => "Bold",
        "斜体" => "Italic",
        "下划线" => "Underline",
        "删除线" => "Strikethrough",
        "行内代码" => "Inline code",
        "链接" => "Link",
        "代码块" => "Code block",
        "无序列表" => "Bulleted list",
        "有序列表" => "Numbered list",
        "任务" => "Task",
        "待办事项" => "To-do list",
        "引用" => "Quote",
        "分割线" => "Divider",
        "高亮块" => "Callout",
        "图片" => "Image",
        "表格" => "Table",
        "分栏" => "Columns",
        "基础" => "Basic",
        "常用" => "Common",
        "更多类型" => "More blocks",
        "文字颜色" => "Text color",
        "背景颜色" => "Background color",
        "我的配色" => "My colors",
        "保存当前配色" => "Save these colors",
        "边框颜色" => "Border color",
        "添加图标" => "Add icon",
        "添加封面" => "Add cover",
        "添加属性" => "Add property",
        "属性" => "Properties",
        "属性名称" => "Property name",
        "属性类型" => "Property type",
        "删除属性" => "Remove property",
        "在源码中编辑" => "Edit in source",
        "源码" => "Source",
        "日期和时间" => "Date & time",
        "列表" => "List",
        "添加…" => "Add…",
        "完成" => "Done",
        "编辑封面" => "Edit cover",
        "移除封面" => "Remove cover",
        "自动换行" => "Wrap lines",
        "取消换行" => "Unwrap lines",
        "文档库内搜索" => "Search documents",
        "网页搜索" => "Search the web",
        "展开" => "Expand",
        "收起" => "Collapse",
        "选择语言" => "Choose language",
        "视频或文件" => "Video or file",
        "清除格式" => "Clear formatting",
        "转换为" => "Turn into",
        "向上插入" => "Insert above",
        "向下插入" => "Insert below",
        "保存" => "Save",
        "关闭" => "Close",
        "缩进和对齐" => "Indent and align",
        "显示行号" => "Line numbers",
        "缩进" => "Indent",
        "颜色" => "Color",
        "在下方添加" => "Add below",
        "分隔线" => "Divider",
        "团队协作" => "Collaboration",
        "列表与块" => "Lists and blocks",
        "媒体" => "Media",
        "表格与画板" => "Tables and boards",
        "小应用" => "Widgets",
        "按钮" => "Button",
        "子页面列表" => "Child pages",
        "日期提醒" => "Date reminder",
        "倒计时" => "Countdown",
        "公式" => "Equation",
        "Craft for macOS 的文档样式：SF Pro 15 / 22，虚点分隔线，蓝色强调。" => "Craft-style typography: SF Pro 15 / 22, dotted dividers and blue accents.",
        "飞书文档的正文样式：16 / 26，标题 Medium，蓝色链接。" => "Feishu-style typography: 16 / 26 body text, medium headings and blue links.",
        "Notion 的默认浅色页面：暖灰正文、紧凑的块、灰底红字的行内代码、深色引用竖线。" => "Warm gray text, compact blocks, red inline code and dark quote borders.",
        "Obsidian 默认主题的浅色模式：紫色强调、浅灰列表符号、更大的标题与段落间距。" => "Purple accents, subtle list markers and generous heading and paragraph spacing.",
        "阅读模式切回编辑" => "Switch from reading to editing",
        "复制 / 剪切 / 粘贴" => "Copy / Cut / Paste",
        "逐字扩选" => "Extend selection by character",
        "逐行扩选" => "Extend selection by line",
        "选到行首 / 行尾" => "Select to start / end of line",
        "选到文档开头 / 结尾" => "Select to start / end of document",
        "# 空格" => "# Space",
        "## 空格" => "## Space",
        "### 空格" => "### Space",
        "1. 空格" => "1. Space",
        "- 空格 或 * 空格" => "- Space or * Space",
        "任务列表" => "To-do list",
        "[] 空格" => "[] Space",
        "增加缩进" => "Increase indent",
        "减少缩进" => "Decrease indent",
        "全文首行缩进" => "Indent all paragraphs",
        "> 空格" => "> Space",
        "代码" => "Code",
        "`代码`" => "`code`",
        "``` 空格 或 ``` 代码语言 空格" => "``` Space or ``` language Space",
        "**文字** 空格" => "**text** Space",
        "*文字* 空格" => "*text* Space",
        "~文字~ 空格" => "~text~ Space",
        "~~文字~~ 空格" => "~~text~~ Space",
        "$$文字$$" => "$$text$$",
        "转为公式" => "Convert to equation",
        "只有同一段里的文字能转为公式" => "Only text within one paragraph can become an equation",
        "单元格里没有能转为公式的文字" => "No text in these cells can become an equation",
        "--- 或 ***" => "--- or ***",
        "阅读模式" => "Reading mode",
        "已切换为阅读模式" => "Switched to reading mode",
        "已切换为编辑模式" => "Switched to editing mode",
        "编辑" => "Edit",
        "可编辑文档" => "Edit this document",
        "阅读" => "Read",
        "仅查看或评论文档" => "View this document",
        "键盘快捷键" => "Keyboard shortcuts",
        "Markdown 是一种快速输入带格式文本的方式，让你书写文档时行云流水，一气呵成，例如输入#空格，即可输入一级标题。" => "Markdown lets you format text as you type. For example, type # followed by Space to create a heading.",
        "页宽设置" => "Page width",
        "查找和替换" => "Find and replace",
        "从“置顶”移除" => "Unpin",
        "添加到“置顶”" => "Pin",
        "下载为" => "Download as",
        "打印" => "Print",
        "显示引用列表" => "Show references",
        "复制为 Markdown" => "Copy as Markdown",
        "粘贴为纯文本" => "Paste as plain text",
        "插入链接" => "Insert link",
        "插入" => "Insert",
        "对齐" => "Align",
        "上移块" => "Move block up",
        "下移块" => "Move block down",
        "复制文件地址" => "Copy file path",
        "已复制文件地址" => "File path copied",
        "已复制图片" => "Image copied",
        "已复制为 Markdown" => "Copied as Markdown",
        "为当前窗口选择合适页宽" => "Choose a page width for this window",
        "默认" => "Default",
        "标准" => "Standard",
        "较宽" => "Wide",
        "全宽" => "Full width",
        "几秒前" => "a few seconds ago",
        "今天" => "Today",
        "昨天" => "Yesterday",
        "前天" => "Two days ago",
        "天" => "d",
        "时" => "h",
        "分" => "min",
        "秒" => "s",
        "无效公式" => "Invalid equation",
        "目录下暂无子页面" => "No child pages yet",
        "切换为宫格视图" => "Switch to grid view",
        "切换为列表视图" => "Switch to list view",
        "当前列表暂无内容" => "Nothing here yet",
        "标题" => "Title",
        "类型" => "Kind",
        "空白文档" => "Untitled",
        "退出" => "Exit",
        "退出批量操作" => "Exit selection mode",
        "点击展开" => "Click to expand",
        "点击折叠" => "Click to collapse",
        "批量操作" => "Select documents",
        "批量管理" => "Manage",
        "无法选中，选择的页面数已到达上限" => "Selection limit reached",
        "在新窗口中打开" => "Open in new window",
        "评论" => "Comment",
        "搜索目标位置" => "Search destinations",
        "移动成功" => "Moved successfully",
        "无搜索结果" => "No results",
        "移动到…" => "Move to…",
        "信息与数据" => "Information and data",
        "概览" => "Overview",
        "最近修改" => "Last modified",
        "文档统计" => "Document statistics",
        "总字数" => "Words",
        "总字符数" => "Characters",
        "大小" => "Size",
        "打印超时，请稍后重试" => "Printing timed out. Please try again.",
        "打印失败，请重试" => "Printing failed. Please try again.",
        "需要 Microsoft Edge WebView2 运行时" => "Requires the Microsoft Edge WebView2 Runtime",
        "没有找到匹配的结果，尝试其他关键词进行搜索" => "No results. Try another search term.",
        "请先关闭正在编辑这些文档的其他窗口，再删除" => "Close other windows editing these documents before deleting them.",
        "删除成功" => "Deleted successfully",
        "资源都在使用中" => "All assets are in use",
        "已添加到“置顶”" => "Pinned",
        "已从“置顶”移除" => "Unpinned",
        "保存失败" => "Save failed",
        "搜索(⌘ + J)" => "Search (⌘ + J)",
        "导出失败，请重试" => "Export failed. Please try again.",
        "正在导出文档" => "Exporting document",
        "文档打印中" => "Printing document",
        "文件格式不支持" => "Unsupported file format",
        "导入失败，请检查文件格式" => "Import failed. Check the file format.",
        "导出 Markdown 设置" => "Export Markdown",
        "内容范围" => "Content",
        "仅文本（不含图片和附件）" => "Text only (no images or attachments)",
        "所有内容" => "All content",
        "即将彻底删除" => "Deleting soon",
        "回收站暂无内容" => "Trash is empty",
        "位置" => "Location",
        "剩余时间" => "Time remaining",
        "恢复成功" => "Restored successfully",
        "已彻底删除" => "Permanently deleted",
        "清空" => "Empty",
        "已清空回收站" => "Trash emptied",
        "清理未使用资源" => "Remove unused assets",
        "移出" => "Move out",
        "确认清空回收站？" => "Empty the Trash?",
        "删除的内容将进入回收站，30 天后自动彻底删除" => "Deleted items will be moved to Trash and permanently deleted after 30 days.",
        "确认恢复？" => "Restore this document?",
        "确认后将恢复至原位置" => "The document will be restored to its original location.",
        "确认彻底删除？" => "Delete permanently?",
        "彻底删除后，该页面及其子页面将无法恢复" => "This page and its child pages cannot be recovered after permanent deletion.",
        "是否隐藏引用列表？" => "Hide references?",
        "选择隐藏后，协作者将无法查看本文的引用列表。如需重新显示，可点击文档右上角的更多按钮“...”，打开“显示引用列表”开关。" => "The reference list will be hidden. To show it again, open the document’s More menu and turn on Show references.",
        "隐藏" => "Hide",
        "是否显示引用列表？" => "Show references?",
        "选择显示后，协作者可再次查看本文的引用列表。" => "The document’s reference list will be visible again.",
        "显示" => "Show",
        "文档保存失败" => "Could not save document",
        "重试" => "Retry",
        "不再提示" => "Do not ask again",
        "放弃修改" => "Discard changes",
        "Oh My Notes · 快速笔记" => "Oh My Notes · Quick note",
        "没有匹配结果，换个关键词试试吧" => "No results. Try another search term.",
        "本文被以下文档所引用" => "Referenced by these documents",
        "隐藏引用列表" => "Hide references",
        "子文档" => "Subdocuments",
        "反向引用" => "Backlinks",
        "本文引用" => "Links from this document",
        "此文档已被删除" => "This document was deleted",
        "本文暂未被其它文档引用" => "No backlinks yet",
        "本文暂未引用其它文档" => "No linked documents yet",
        "查看更多" => "Show more",
        "表情符号" => "Emoji",
        "动物" => "Animals",
        "食物" => "Food",
        "活动" => "Activities",
        "地点" => "Places",
        "物件" => "Objects",
        "符号" => "Symbols",
        "最近" => "Recent",
        "随机" => "Random",
        "移除" => "Remove",
        "输入“/”快速插入内容" => "Type / to insert content",
        "点击更换图标" => "Click to change icon",
        "请输入标题" => "Enter a title",
        "确认" => "Confirm",
        "文本" => "Text",
        "复制原始网页链接" => "Copy original link",
        "链接已复制到剪贴板" => "Link copied to clipboard",
        "编辑链接" => "Edit link",
        "移除链接" => "Remove link",
        "渐变" => "Gradients",
        "极光" => "Aurora",
        "山峦" => "Mountains",
        "几何" => "Geometry",
        "上传图片" => "Upload image",
        "展示文档信息" => "Show document information",
        "更换图标" => "Change icon",
        "拖拽以调整图片的位置" => "Drag to reposition the image",
        "选择图片" => "Choose image",
        "调整图片位置" => "Reposition image",
        "官方图库" => "Gallery",
        "本地上传" => "Upload",
        "推荐使用尺寸为 2,000 × 400 的图片，显示效果最佳" => "For best results, use a 2,000 × 400 image.",
        "新增分栏" => "Add column",
        "图片格式仅支持 jpeg、jpg、png、gif、webp、bmp" => "Supported image formats: JPEG, JPG, PNG, GIF, WebP and BMP",
        "识别图片宽高失败" => "Could not read image dimensions",
        "上传图片大小不能超过 20 MB" => "Images must be 20 MB or smaller",
        "文件不存在" => "File not found",
        "文件夹不存在" => "Folder not found",
        "这个文件夹在文档库里，它的内容已经在我的文档中" => "This folder is inside the library; its notes are already in My documents",
        "加载失败，" => "Could not load. ",
        "点击重试" => "Retry",
        "图片过小，请放大后重试" => "Image too small. Enlarge it and try again.",
        "保存裁剪" => "Save crop",
        "裁剪" => "Crop",
        "重置图片" => "Reset image",
        "编辑描述" => "Edit caption",
        "添加描述" => "Add caption",
        "上一张" => "Previous image",
        "下一张" => "Next image",
        "缩小" => "Zoom out",
        "放大" => "Zoom in",
        "适应页面" => "Fit to page",
        "原始尺寸" => "Actual size",
        "旋转" => "Rotate",
        "红色" => "Red",
        "橙色" => "Orange",
        "黄色" => "Yellow",
        "绿色" => "Green",
        "蓝色" => "Blue",
        "紫色" => "Purple",
        "灰色" => "Gray",
        "倒计时已结束" => "Countdown finished",
        "设置的倒计时时间必须晚于当前 GMT+8 的时间" => "Choose a time later than the current time in GMT+8.",
        "输入倒计时时长" => "Enter duration",
        "选择具体日期" => "Choose date and time",
        "倒计时结束时显示气泡提醒" => "Show a notification when the countdown ends",
        "倒计时设置" => "Countdown settings",
        "一" => "Mon",
        "二" => "Tue",
        "三" => "Wed",
        "四" => "Thu",
        "五" => "Fri",
        "六" => "Sat",
        "日" => "Sun",
        "周一" => "Mon",
        "周二" => "Tue",
        "周三" => "Wed",
        "周四" => "Thu",
        "周五" => "Fri",
        "周六" => "Sat",
        "周日" => "Sun",
        "事件发生时" => "At time of event",
        "提前 5 分钟" => "5 minutes before",
        "提前 15 分钟" => "15 minutes before",
        "提前 30 分钟" => "30 minutes before",
        "提前 1 小时" => "1 hour before",
        "提前 2 小时" => "2 hours before",
        "提前 1 天" => "1 day before",
        "提前 2 天" => "2 days before",
        "提前 1 周" => "1 week before",
        "当天 (09:00)" => "Same day (09:00)",
        "提前 1 天 (09:00)" => "1 day before (09:00)",
        "提前 2 天 (09:00)" => "2 days before (09:00)",
        "提前 1 周 (09:00)" => "1 week before (09:00)",
        "当天 (18:00)" => "Same day (18:00)",
        "明天" => "Tomorrow",
        "设置时间" => "Set time",
        "提醒" => "Reminder",
        "收起目录" => "Hide table of contents",
        "展开目录" => "Show table of contents",
        "#### 空格" => "#### Space",
        "##### 空格" => "##### Space",
        "列" => "columns",
        "行" => "rows",
        "插入列" => "Insert column",
        "插入行" => "Insert row",
        "添加 LaTeX 公式" => "Add LaTeX equation",
        "上一处" => "Previous match",
        "下一处" => "Next match",
        "查找" => "Find",
        "替换为" => "Replace with",
        "全部替换" => "Replace all",
        "正则表达式" => "Regular expression",
        "正则有误" => "Invalid regex",
        "替换" => "Replace",
        "请输入代码块名称" => "Enter code block name",
        "输入图片描述" => "Enter image caption",
        "输入评论" => "Add a comment",
        "编辑回复" => "Edit reply",
        "回复" => "Reply",
        "新编号为" => "Start at",
        "继续之前的编号" => "Continue numbering",
        "开始新列表" => "Start new list",
        "修改编号值" => "Change list number",
        "未能找到相关结果" => "No results found",
        "插入支持富文本的表格" => "Insert a rich text table",
        "选择栏数" => "Choose number of columns",
        "字体颜色" => "Text color",
        "恢复默认" => "Reset to default",
        "填充颜色" => "Fill color",
        "按 ESC 完成输入" => "Press Esc to finish",
        "无匹配结果" => "No matches",
        "粗体" => "Bold",
        "**文本** 空格" => "**text** Space",
        "~~文本~~ 空格" => "~~text~~ Space",
        "*文本* 空格" => "*text* Space",
        "~文本~ 空格" => "~text~ Space",
        "拆分单元格" => "Split cells",
        "合并单元格" => "Merge cells",
        "单元格背景颜色" => "Cell background",
        "删除列" => "Delete columns",
        "删除行" => "Delete rows",
        "上方插入行" => "Insert row above",
        "下方插入行" => "Insert row below",
        "左侧插入列" => "Insert column left",
        "右侧插入列" => "Insert column right",
        "清空内容" => "Clear contents",
        "删除表格" => "Delete table",
        "顶部对齐" => "Align top",
        "垂直居中" => "Align middle",
        "底部对齐" => "Align bottom",
        "标题行" => "Header row",
        "标题列" => "Header column",
        "均分列宽" => "Distribute columns evenly",
        "添加标题" => "Add caption",
        "编辑标题" => "Edit caption",
        "粘贴或输入链接" => "Paste or enter a link",
        "输入文本" => "Enter text",
        "在文档内查找" => "Find in document",
        "请输入文字" => "Enter text",
        "编号" => "Number",
        "请输入公式" => "Enter an equation",
        "插入图片" => "Insert image",
        "请输入按钮" => "Enter button text",
        "请输入链接地址" => "Enter link URL",
        "按钮不能为空" => "Button text is required",
        "按钮文字不能超过 200 个字" => "Button text must be 200 characters or fewer",
        "超链接不合法，请重新输入" => "Invalid link. Please enter a valid URL.",
        "当前位置暂不支持该功能" => "This action is not available here.",
        "按钮文字" => "Button text",
        "按钮颜色" => "Button color",
        "执行操作" => "Action",
        "超链接地址" => "Link URL",
        "选择按钮类型" => "Choose button type",
        "无法播放" => "Cannot play",
        "暂停" => "Pause",
        "播放" => "Play",
        "取消静音" => "Unmute",
        "静音" => "Mute",
        "预览" => "Preview",
        "全屏" => "Full screen",
        "文本视图" => "Text view",
        "卡片视图" => "Card view",
        "预览视图" => "Preview view",
        "插入视频或文件" => "Insert video or file",
        "文件读取失败" => "Could not read file",
        "未命名文档" => "Untitled",
        "画板" => "Board",
        "查看" => "Open",
        "退出全屏" => "Exit full screen",
        "上周" => "Last week",
        "上月" => "Last month",
        "下周" => "Next week",
        "下月" => "Next month",
        "不为空" => "Is not empty",
        "不包含" => "Does not contain",
        "不展示" => "None",
        "不等于" => "Is not",
        "业务" => "Business",
        "中等" => "Medium",
        "为空" => "Is empty",
        "人员" => "Person",
        "人民币" => "Chinese yuan",
        "任一" => "any",
        "位" => "places",
        "低" => "Short",
        "俄罗斯卢布" => "Russian ruble",
        "修改字段/列" => "Edit field",
        "倒序" => "Descending",
        "允许关联多条记录" => "Allow linking to multiple records",
        "全部展开" => "Expand all",
        "全部折叠" => "Collapse all",
        "全部显示" => "Show all",
        "全部隐藏" => "Hide all",
        "公式内容" => "Formula",
        "公式有效" => "Formula is valid",
        "关联" => "Link",
        "关联到" => "Link to",
        "关联字段" => "Link field",
        "关联的数据库" => "Linked database",
        "具体日期" => "Exact date",
        "冻结至此字段/列" => "Freeze up to this field",
        "函数" => "Functions",
        "分组" => "Group",
        "创建于" => "Created",
        "删除字段/列" => "Delete field",
        "主字段作为记录标题保留" => "Kept as each record’s title",
        "撤销可以恢复。" => "Undo brings it back.",
        "删除数据库" => "Delete database",
        "删除视图" => "Delete view",
        "删除记录" => "Delete record",
        "删除选项" => "Delete option",
        "加拿大元" => "Canadian dollar",
        "包含" => "Contains",
        "千分位" => "Thousands separator",
        "千分位（小数点）" => "Thousands separator (decimal)",
        "单选" => "Single select",
        "印度卢比" => "Indian rupee",
        "原样引用" => "Original values",
        "去重" => "Unique values",
        "双向关联" => "Two-way link",
        "取消冻结" => "Unfreeze",
        "取消选择" => "Deselect",
        "合并文本" => "Join text",
        "向上插入 1 行" => "Insert row above",
        "向下插入 1 行" => "Insert row below",
        "向右插入字段/列" => "Insert field right",
        "向左插入字段/列" => "Insert field left",
        "唯一值" => "Unique",
        "地理位置" => "Location",
        "填色" => "Color",
        "复制为 Markdown 表格" => "Copy as Markdown table",
        "复制字段/列" => "Duplicate field",
        "复制视图" => "Duplicate view",
        "复选框" => "Checkbox",
        "多维表格" => "Base",
        "多选" => "Multiple select",
        "大于" => "Greater than",
        "大于或等于" => "Greater than or equal",
        "字段与函数" => "Fields and functions",
        "字段引用" => "Field references",
        "字段格式" => "Format",
        "字段类型" => "Field type",
        "字段配置" => "Fields",
        "导入 CSV 为新数据库" => "Import CSV as new database",
        "导出为 CSV" => "Export as CSV",
        "复制单元格" => "Copy cells",
        "填充序列" => "Fill series",
        "填充选项" => "Fill options",
        "小于" => "Less than",
        "小于或等于" => "Less than or equal",
        "小数位数" => "Decimal places",
        "已勾选" => "Checked",
        "已填写" => "Filled",
        "已填写占比" => "Percent filled",
        "巴西雷亚尔" => "Brazilian real",
        "常规" => "General",
        "平均值" => "Average",
        "成员" => "Members",
        "所有" => "all",
        "按 A 到 Z 排序" => "Sort A to Z",
        "按 Z 到 A 排序" => "Sort Z to A",
        "按此字段分组" => "Group by this field",
        "按此字段筛选" => "Filter by this field",
        "排序" => "Sort",
        "搜索记录" => "Search records",
        "数字" => "Number",
        "数字格式" => "Number format",
        "数据库" => "Database",
        "嵌入文档" => "Embed Document",
        "打开" => "Open",
        "整数" => "Integer",
        "新增字段" => "Add field",
        "新增记录" => "Add record",
        "新建数据库" => "New database",
        "新建视图" => "New view",
        "新建选项" => "Create option",
        "新记录默认填入创建日期" => "Default to the creation date",
        "无法读取数据库" => "Could not read the database",
        "无法读取文件夹" => "Could not read the folder",
        "无结果" => "No results",
        "日历" => "Calendar",
        "日历视图" => "Calendar view",
        "日期格式" => "Date format",
        "早于" => "Is before",
        "显示时间" => "Include time",
        "晚于" => "Is after",
        "最后更新于" => "Last modified",
        "最后更新时间" => "Last modified time",
        "最大值" => "Max",
        "最大分值" => "Maximum",
        "最小值" => "Min",
        "最早" => "Earliest",
        "最晚" => "Latest",
        "未分类" => "Uncategorized",
        "未勾选" => "Unchecked",
        "未命名数据库" => "Untitled database",
        "未命名记录" => "Untitled record",
        "未填写" => "Empty",
        "未填写占比" => "Percent empty",
        "未来 30 天内" => "Next 30 days",
        "未来 7 天内" => "Next 7 days",
        "本周" => "This week",
        "本月" => "This month",
        "条码" => "Barcode",
        "查找引用" => "Lookup",
        "查找或创建选项" => "Find or create an option",
        "查看详情" => "Open record",
        "打开链接" => "Open link",
        "⌘ + 点击" => "⌘ + click",
        "一起删除" => "Delete both",
        "保留笔记" => "Keep the notes",
        "找不到笔记" => "Note not found",
        "指向已有笔记" => "Point to an existing note",
        "搜索笔记" => "Search notes",
        "整页打开" => "Open as a page",
        "新建笔记" => "New note",
        "没有笔记" => "No notes",
        "独立的数据库才能加笔记列" => "Only a database of its own can have a note column",
        "空笔记" => "Empty",
        "笔记" => "Note",
        "欧元" => "Euro",
        "求和" => "Sum",
        "没有符合筛选条件的记录" => "No records match the filter",
        "没有记录" => "No records",
        "没有选项" => "No options",
        "添加人员" => "Add person",
        "添加成员" => "Add member",
        "添加条件" => "Add condition",
        "添加记录" => "Add record",
        "添加选项" => "Add option",
        "添加附件" => "Add attachment",
        "港元" => "Hong Kong dollar",
        "澳大利亚元" => "Australian dollar",
        "瑞士法郎" => "Swiss franc",
        "甘特图" => "Gantt",
        "甘特视图" => "Gantt view",
        "电话号码" => "Phone",
        "百分比" => "Percent",
        "百分比（小数点）" => "Percent (decimal)",
        "看板" => "Kanban",
        "看板视图" => "Kanban view",
        "看板需要按单选字段分组，请先添加一个单选字段" => "A kanban is grouped by a single select field: add one first",
        "空" => "Empty",
        "等于" => "Is",
        "筛选" => "Filter",
        "统计" => "Summary",
        "编号前缀" => "Prefix",
        "编号前缀，例如 NO." => "Prefix, e.g. NO.",
        "美元" => "US dollar",
        "自动编号" => "Auto number",
        "英镑" => "Pound sterling",
        "行高" => "Row height",
        "表单" => "Form",
        "表单视图" => "Form view",
        "表格视图" => "Grid view",
        "要引用的字段" => "Field to look up",
        "计数" => "Count",
        "计数（非空）" => "Count (non-empty)",
        "计算方式" => "Calculation",
        "记录总数" => "Count",
        "设置分组条件" => "Group by",
        "设置填色条件" => "Color rows",
        "设置排序条件" => "Sort by",
        "设置筛选条件" => "Filter",
        "设置行高" => "Row height",
        "评分" => "Rating",
        "请先添加关联字段" => "Add a link field first",
        "已删除的数据库" => "Deleted database",
        "是" => "Yes",
        "否" => "No",
        "已删除的字段" => "Deleted field",
        "这个字段来自有多张表的旧文件：它照常显示，设置不能再修改。" => "This field comes from an older file with several tables. It still shows its values, but its settings can no longer be changed.",
        "请输入" => "Enter",
        "请输入字段标题" => "Field name",
        "请输入选项" => "Option name",
        "请输入默认值" => "Default value",
        "请选择人员" => "Choose people",
        "请选择关联字段" => "Choose a link field",
        "请选择关联字段和要引用的字段" => "Choose a link field and the field to look up",
        "请选择日期" => "Choose a date",
        "请选择要引用的字段" => "Choose the field to look up",
        "请选择记录" => "Choose records",
        "请选择选项" => "Choose options",
        "货币" => "Currency",
        "超链接" => "URL",
        "超高" => "Extra tall",
        "适应内容" => "Fit to content",
        "输入名字后回车添加" => "Type a name and press Enter",
        "输入名称后回车新建选项" => "Type a name and press Enter to create an option",
        "过去 30 天内" => "Past 30 days",
        "过去 7 天内" => "Past 7 days",
        "过去 N 天内" => "Past N days",
        "未来 N 天内" => "Next N days",
        "天数" => "Days",
        "还没有附件" => "No attachments yet",
        "进度" => "Progress",
        "选择一个单选或人员字段作为看板的分组依据" => "Choose a single select or person field to stack the kanban by",
        "选择字段" => "Choose a field",
        "选择条件" => "Add",
        "选项倒序" => "Options, last first",
        "选项内容" => "Options",
        "选项名称" => "Option name",
        "选项顺序" => "Options, first to last",
        "阿联酋迪拉姆" => "UAE dirham",
        "附件" => "Attachment",
        "隐藏字段/列" => "Hide field",
        "韩元" => "South Korean won",
        "顺序" => "Ascending",
        "高" => "Tall",
        "高级" => "Advanced",
        "默认值" => "Default value",
        "日期" => "Date",
        "添加" => "Add",
        "清除" => "Clear",
        "未命名画板" => "Untitled board",
        "退出画板" => "Exit board",
        "空画板" => "Empty board",
        "双击打开画板" => "Double-click to open the board",
        "重置缩放" => "Reset zoom",
        "缩放到全部内容" => "Zoom to fit all elements",
        "打开超链接" => "Open link",
        "关注文档更新" => "Follow document updates",
        "刚刚" => "just now",
        "文档不存在" => "Document not found",
        "文档文件已不在原处，可能已被移动或删除" => "The document's file is no longer where it was. It may have been moved or deleted.",
        "文档已被另一个实例修改，未覆盖磁盘内容。请另存副本或重新载入磁盘版本" => "Another instance modified this document. The file was not overwritten. Save a copy or reload the version on disk.",
        "这个文档库由更新版本的 Oh My Notes 创建，部分内容可能无法正确显示，请升级后再编辑" => "These documents were created by a newer version of Oh My Notes. Update the app before editing them.",
        "用户名" => "Username",
        "添加单词" => "Add a word",
        "空间名称" => "Space name",
        "搜索字体" => "Search fonts",
        "搜索快捷键" => "Search shortcuts",
        "跟随系统" => "System",
        "Cloudflare API 令牌" => "Cloudflare API token",
        "已保存的令牌，留空不改" => "Saved token; leave empty to keep it",
        "如 ABCD-EFGH-…，以前的 24 个词也可以" => "Like ABCD-EFGH-…, or the 24 words of an older code",
        "恢复密码" => "Recovery password",
        "至少 12 位" => "At least 12 characters",
        "再输一次" => "Type it again",
        "视图设置" => "View settings",
        "新建单选字段" => "New single select field",
        "新建日期字段" => "New date field",
        "开始日期" => "Start date",
        "结束日期" => "End date",
        "时间粒度" => "Time scale",
        "表单描述" => "Form description",
        "必填" => "Required",
        "状态" => "Status",
        "待办" => "To do",
        "进行中" => "In progress",
        "已完成" => "Done",
        "按日" => "Day",
        "按周" => "Week",
        "按月" => "Month",
        "无效数字" => "Invalid number",
        "提交" => "Submit",
        "重置" => "Reset",
        "已提交记录" => "Record submitted",
        "未排期" => "Unscheduled",
        _ => text,
    }
}

#[macro_export]
macro_rules! localized_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        $crate::settings::localized($crate::settings::lang(), $zh, || format!($zh $(, $arg)*), || format!($en $(, $arg)*))
    };
}

pub fn display_title(title: &str) -> String { crate::model::display_title(title) }

pub fn diagnostic(message: &str) -> String {
    let l = lang();
    if l != Lang::Zh && l != Lang::En
        && let Some(s) = crate::l10n::get(l, message).map(str::to_string).or_else(|| crate::l10n::refill_any(l, message)) { return s; }
    diagnostic_for(message, english())
}

fn diagnostic_for(message: &str, english: bool) -> String {
    if !english { return message.to_string(); }
    const TEMPLATES: &[(&str, &str)] = &[
        ("无法读取文档索引：{}", "Could not read document index: {}"),
        ("无法读取回收站索引：{}", "Could not read Trash index: {}"),
        ("文档索引已损坏，已从备份恢复（原文件保留为 {}）", "Document index was damaged and restored from backup (original retained as {})."),
        ("回收站索引已损坏，已从备份恢复（原文件保留为 {}）", "Trash index was damaged and restored from backup (original retained as {})."),
        ("文档索引已损坏且没有可用备份，部分文档的置顶、层级等信息已重置（原文件保留为 {}）", "Document index was damaged with no usable backup. Some pins and document hierarchy were reset (original retained as {})."),
        ("回收站索引已损坏且没有可用备份，部分文档的置顶、层级等信息已重置（原文件保留为 {}）", "Trash index was damaged with no usable backup. Some metadata was reset (original retained as {})."),
        ("回收站已存在同名文档，未覆盖：{}", "A document with this ID already exists in Trash and was not overwritten: {}"),
        ("文档库已存在同名文档，未覆盖：{}", "A document with this ID already exists in Documents and was not overwritten: {}"),
        ("文档已移入回收站，文档索引清理失败：{}", "Document moved to Trash, but the document index could not be cleaned up: {}"),
        ("回收站目录读取不完整：{}", "Could not fully read the Trash directory: {}"),
        ("无法清理过期回收站文档 {}：{}", "Could not remove expired Trash document {}: {}"),
        ("回收站索引保存失败：{}", "Could not save Trash index: {}"),
        ("无效的文档编号", "Invalid document ID"),
        ("回收站中的这项内容指向文档库以外，未恢复", "This Trash item points outside the library and was not restored"),
        ("恢复的文档原是文档库以外的文件，已放进文档库", "The restored document was a file outside the library; it was put in the library"),
        ("上次未完成的格式升级留下的记录无效，没有按它清理（记录保留为 {}）", "The record left by an unfinished format upgrade is invalid and was not used for cleanup (kept as {})"),
        ("{}还在 iCloud 上没有下载，这次没有读取", "{} is still only in iCloud and wasn't read this time"),
        ("{}被 iCloud 移到了云端（优化 Mac 储存空间），这次没能下载回来；为免覆盖其他设备的内容，没有保存。请确认已联网、iCloud 云盘正常，稍后再试", "{} was moved to iCloud (Optimise Mac Storage) and couldn't be downloaded in time, so nothing was saved, so as not to overwrite another device's data. Check that you're online and iCloud Drive is working, then try again"),
        ("这篇文档还在从 iCloud 下载，请稍后再打开", "This document is still downloading from iCloud. Open it again in a moment."),
        ("恢复文档 {} 失败，已恢复的文档保留在文档库", "Could not restore document {}. Documents already restored remain in Documents."),
        ("文档已恢复，回收站索引清理失败：{}", "Document restored, but the Trash index could not be cleaned up: {}"),
        ("已在这个文件夹里", "Already in this folder"),
        ("不能移动到自身或后代文件夹中", "A folder can't move into itself or a folder inside it"),
        ("已存在同名文件：{}", "A file with this name is already there: {}"),
        ("文档或文件夹不存在", "This page or folder is no longer here"),
        ("旧格式的文档库没有真实文件夹", "Move the library to real folders first"),
        ("单独打开的文件只能复制进文件夹", "A file opened on its own is copied into a folder, not moved"),
        ("目标位置已改变，请重试", "The folder changed. Try again."),
        ("目标文件夹里已有相同编号的文档", "That folder already has a page with this ID"),
    ];
    for (source, target) in TEMPLATES {
        let parts: Vec<_> = source.split("{}").collect();
        let Some(mut rest) = message.strip_prefix(parts[0]) else { continue };
        let mut values = Vec::new();
        let mut matched = true;
        for (i, suffix) in parts.iter().enumerate().skip(1) {
            let split = if i == parts.len() - 1 { rest.strip_suffix(suffix).map(|v| (v, "")) } else { rest.split_once(suffix) };
            let Some((value, next)) = split else { matched = false; break };
            values.push(value);
            rest = next;
        }
        if matched && rest.is_empty() {
            let mut result = String::new();
            let mut fragments = target.split("{}");
            result.push_str(fragments.next().unwrap_or_default());
            for (value, fragment) in values.iter().zip(fragments) { result.push_str(value); result.push_str(fragment); }
            return result;
        }
    }
    localize(message, true).to_string()
}

#[cfg(test)]
mod tests {
    use super::{arrange, diagnostic_for, display_title, lang_for_locale, localize, Choice, Lang, Preferences};
    use fdl_core::vfs::PathExt as _;

    fn fonts(list: &[Choice]) -> Vec<String> { list.iter().filter_map(|c| match c { Choice::Font { .. } => c.key(), _ => None }).collect() }
    fn headers(list: &[Choice]) -> Vec<String> { list.iter().filter_map(|c| if let Choice::Header(h) = c { Some(h.to_string()) } else { None }).collect() }

    #[test]
    fn ui_keys_and_menu_tables_have_english_translations() {
        fn check(key: &str) {
            if key.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                assert_ne!(localize(key, true), key, "Missing English UI translation: {key}");
                assert_eq!(localize(key, false), key);
            }
        }
        fn walk(dir: &std::path::Path, pattern: &regex::Regex) {
            for entry in fdl_core::vfs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.fs_is_dir() { walk(&path, pattern); }
                else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = fdl_core::vfs::read_to_string(path).unwrap();
                    for hit in pattern.captures_iter(source.split("#[cfg(test)]").next().unwrap()) { check(&hit[1]); }
                }
            }
        }
        let pattern = regex::Regex::new(r#"settings::(?:text|label)\("([^"\\]*)""#).unwrap();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &pattern);
        for item in crate::editor::menus::SLASH_ITEMS { check(item.label); }
        for item in crate::editor::menus::TURN_ITEMS { check(item.label); check(item.tip); if let Some(md) = item.md { check(md); } }
        for group in crate::editor::menus::GROUPS { check(group.title); }
    }

    #[test]
    fn localization_diagnostics_and_locale_resolution() {
        let source = "无法清理过期回收站文档 我的笔记.xml：Permission denied";
        assert_eq!(diagnostic_for(source, false), source);
        assert_eq!(diagnostic_for(source, true), "Could not remove expired Trash document 我的笔记.xml: Permission denied");
        assert_eq!(diagnostic_for("文档索引已损坏，已从备份恢复（原文件保留为 index.json.bad）", true), "Document index was damaged and restored from backup (original retained as index.json.bad).");
        assert_eq!(diagnostic_for("已存在同名文件：项目/甲.xml", true), "A file with this name is already there: 项目/甲.xml");
        assert_eq!(diagnostic_for("目标位置已改变，请重试", true), "The folder changed. Try again.");
        assert_eq!(diagnostic_for("unknown OS error", true), "unknown OS error");
        for title in ["收藏", "未命名文档", "My notes", "我的中文笔记"] { assert_eq!(display_title(title), title); }
        for (i, l) in Lang::ALL.into_iter().enumerate() { assert_eq!(l as usize, i, "{l:?}"); }
        for tag in ["zh-TW", "zh_TW.UTF-8", "zh-Hant", "zh-Hant-TW", "zh-Hant-HK", "zh-HK", "zh-MO"] { assert_eq!(lang_for_locale(tag), Some(Lang::ZhTw), "{tag}"); }
        for tag in ["zh", "zh-CN", "zh_CN.UTF-8", "zh-Hans", "zh-Hans-CN", "zh-SG", "zh-Hans-HK"] { assert_eq!(lang_for_locale(tag), Some(Lang::Zh), "{tag}"); }
        assert_eq!((lang_for_locale("fr_FR.UTF-8"), lang_for_locale("tr-TR"), lang_for_locale("C.UTF-8")), (Some(Lang::Fr), Some(Lang::Tr), None));
        for (json, expected) in [
            (r#"{"english":false}"#, Lang::Zh), (r#"{"english":true}"#, Lang::En), (r#"{"english":true,"language":"zh-TW"}"#, Lang::ZhTw),
            (r#"{"english":true,"language":"zh-Hant"}"#, Lang::ZhTw), (r#"{"english":true,"language":"ko"}"#, Lang::Ko),
            (r#"{"english":true,"language":"ar"}"#, Lang::Ar), (r#"{"english":true,"language":"tr"}"#, Lang::Tr), (r#"{"english":true,"language":"xx"}"#, Lang::En),
        ] {
            assert_eq!(serde_json::from_str::<Preferences>(json).unwrap().lang(), expected, "{json}");
        }
        let mut p: Preferences = serde_json::from_str(r#"{"english":false}"#).unwrap();
        p.set_lang(Lang::Ko);
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!((j["language"].as_str(), j["english"].as_bool()), (Some("ko"), Some(true)));
        p.set_lang(Lang::ZhTw);
        assert_eq!((p.language.as_str(), p.english), ("zh-TW", true));
        p.set_lang(Lang::Zh);
        assert!(!p.english);
    }

    #[test]
    fn preferences_migration_defaults_and_privacy_safety() {
        use crate::store::{Meta, PageWidth};
        assert_eq!(Preferences::default().theme_id(), "feishu");
        for (json, expected) in [(r#"{}"#, "feishu"), (r#"{"feishu":false}"#, "craft"), (r#"{"feishu":true}"#, "feishu"), (r#"{"theme":"notion","feishu":false}"#, "notion"), (r#"{"theme":"craft","feishu":true}"#, "craft"), (r#"{"theme":"my-theme"}"#, "my-theme")] {
            let saved: Preferences = serde_json::from_str(json).unwrap();
            let round: Preferences = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
            assert_eq!((saved.theme_id().as_str(), round.theme_id().as_str()), (expected, expected));
        }
        let expected_def = serde_json::to_value(Preferences { language: String::new(), ..Preferences::default() }).unwrap();
        assert_eq!(serde_json::to_value(serde_json::from_str::<Preferences>("{}").unwrap()).unwrap(), expected_def);
        assert_eq!(serde_json::to_value(serde_json::from_str::<Preferences>(r#"{"unknown_future_pref":42}"#).unwrap()).unwrap(), expected_def);

        assert!(!Preferences::default().spell_check);
        assert!(!serde_json::from_str::<Preferences>(r#"{"spell_check":true,"grammar_check":false}"#).unwrap().spell_check);
        let spell_json = serde_json::to_string(&Preferences { spell_check: true, ..Preferences::default() }).unwrap();
        assert!(spell_json.contains(r#""check_spelling":true"#) && !spell_json.contains(r#""spell_check""#) && serde_json::from_str::<Preferences>(&spell_json).unwrap().spell_check);

        let saved_new: Preferences = serde_json::from_str("{\"new_default\":\"markdown\",\"last_new\":\"doc\"}").unwrap();
        assert!(super::quick_new_markdown(&serde_json::from_slice::<Preferences>(&serde_json::to_vec(&saved_new).unwrap()).unwrap(), false));
        assert!(!super::quick_new_markdown(&serde_json::from_str::<Preferences>("{\"new_default\":\"doc\"}").unwrap(), true));
        assert!(super::quick_new_markdown(&serde_json::from_str::<Preferences>("{\"last_new\":\"markdown\"}").unwrap(), false));
        assert!(super::quick_new_markdown(&Preferences::default(), true) && !super::quick_new_markdown(&Preferences::default(), false));

        assert_eq!(["", "wide", "full"].map(super::page_width_of), [0, 1, 2]);
        assert_eq!(["", "small", "hidden", "huge"].map(super::title_mode_of), [0, 1, 2, 0]);
        assert_eq!(["", "open", "closed", "other"].map(super::outline_mode_of), [0, 1, 2, 0]);
        let empty_prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert!(empty_prefs.outline_open && empty_prefs.outline_mode.is_empty() && super::outline_initial_pinned_of(&empty_prefs));
        assert!(!super::outline_initial_pinned_of(&Preferences { outline_mode: String::new(), outline_open: false, ..Preferences::default() }));
        assert!(super::outline_initial_pinned_of(&Preferences { outline_mode: "open".into(), outline_open: false, ..Preferences::default() }));
        assert!(!super::outline_initial_pinned_of(&Preferences { outline_mode: "closed".into(), outline_open: true, ..Preferences::default() }));
        assert_eq!([0, 1, 7, 365].map(super::history_retention_label), ["Keep forever", "1 day", "7 days", "365 days"]);
        assert_eq!(["compact", "", "comfortable"].map(super::sidebar_density_px_of), [28., 32., 38.]);
        let none = Meta::default();
        let meta_json = serde_json::to_string(&none).unwrap();
        assert!(!meta_json.contains("width"));
        assert_eq!(serde_json::from_str::<Meta>(&meta_json.replacen('{', "{\"width\":\"wide\",", 1)).unwrap().width, Some(PageWidth::Wide));
        assert!(serde_json::to_string(&Meta { width: Some(PageWidth::Standard), ..none }).unwrap().contains("\"width\":\"standard\""));

        let mut cp = Preferences { last_code_lang: "Bash".into(), last_code_wrap: Some(true), sidebar_closed: true, glass_whole_app: true, workbench_atmosphere: "meadow".into(), ..Preferences::default() };
        let back: Preferences = serde_json::from_str(&serde_json::to_string(&cp).unwrap()).unwrap();
        assert!(back.last_code_lang == "Bash" && back.last_code_wrap == Some(true) && back.effective_code_wrap() && back.sidebar_closed && back.glass_whole_app && back.workbench_atmosphere == "meadow");
        cp.code_wrap = true;
        cp.last_code_wrap = Some(false);
        assert!(!cp.effective_code_wrap());
        cp.toggle_code_wrap();
        assert!(cp.code_wrap && cp.last_code_wrap.is_none() && cp.effective_code_wrap());

        let legacy: Preferences = serde_json::from_str(r#"{"usage_stats":true,"crash_reports":true,"opaque_window":true,"theme":"craft","ui_font":"large"}"#).unwrap();
        assert_eq!((legacy.effective_glass_opacity(), legacy.ui_family.as_str(), legacy.doc_family.as_str(), legacy.doc_size.as_str(), legacy.ui_font.as_str()), (1.0, "", "", "", "large"));
        let ser = serde_json::to_string(&legacy).unwrap();
        assert!(!ser.contains("usage_stats") && !ser.contains("crash_reports") && !legacy.glass_whole_app);
        let def_p = Preferences::default();
        assert!((def_p.effective_glass_opacity() - crate::theme::DEFAULT_GLASS_OPACITY).abs() < 1e-6);
        assert!((Preferences { glass_opacity: Some(0.6), opaque_window: true, ..def_p.clone() }.effective_glass_opacity() - 0.6).abs() < 1e-6);
        assert!((Preferences { glass_opacity: Some(f32::NAN), opaque_window: false, ..def_p }.effective_glass_opacity() - crate::theme::DEFAULT_GLASS_OPACITY).abs() < 1e-6);
    }

    #[test]
    fn font_list_is_grouped_and_searched() {
        let all: Vec<String> = ["Georgia", "Helvetica", "Menlo", "PingFang SC", "Songti SC", "Kaiti SC", "Webdings", "LXGW WenKai"].map(String::from).to_vec();
        let dl: Vec<_> = ["lxgw-wenkai", "zhuque-fangsong"].iter().filter_map(|id| crate::font_downloads::entry(id)).collect();
        let zh = arrange("", false, &all, &dl, &[], &[], Lang::Zh, false);
        assert_eq!(zh[0], Choice::Reset);
        assert_eq!(headers(&zh), ["Chinese sans", "Chinese serif", "Kai & handwriting", "Monospace", "Sans serif", "Serif"]);
        assert_eq!(fonts(&zh), ["PingFang SC", "Songti SC", "\u{1}zhuque-fangsong", "Kaiti SC", "\u{1}lxgw-wenkai", "Menlo", "Helvetica", "Georgia"]);
        assert!(matches!(zh.last(), Some(Choice::Others(1, false))));
        assert!(fonts(&arrange("", true, &all, &dl, &[], &[], Lang::Zh, false)).contains(&"Webdings".to_string()));
        assert_eq!(&fonts(&arrange("", false, &all, &dl, &[], &[], Lang::En, false))[..3], ["Helvetica", "Georgia", "Menlo"]);
        let top = arrange("", false, &all, &dl, &["Georgia".into()], &["Menlo".into(), "Gone".into()], Lang::Zh, false);
        assert_eq!(&headers(&top)[..2], ["Favorites", "Recent"]);
        assert_eq!(&fonts(&top)[..2], ["Georgia", "Menlo"]);
        let hits = arrange("song", false, &all, &dl, &[], &[], Lang::Zh, false);
        assert_eq!(fonts(&hits), ["Songti SC", "\u{1}zhuque-fangsong"]);
        assert!(!hits.contains(&Choice::Reset) && headers(&hits).is_empty());
        assert_eq!(fonts(&arrange("朱雀", false, &all, &dl, &[], &[], Lang::Zh, false)), ["\u{1}zhuque-fangsong"]);
        let code = arrange("", false, &all, &[], &[], &[], Lang::Zh, true);
        assert_eq!((headers(&code)[0].as_str(), fonts(&code)[0].as_str()), ("Monospace", "Menlo"));
    }

    #[test]
    fn update_settings_surface_github_release_asset_and_notes() {
        use crate::update::Manifest;
        assert_eq!((crate::update::REPO_URL, crate::update::RELEASES_URL, crate::update::RELEASES_LATEST_URL, crate::update::GITHUB_LATEST_API),
            ("https://github.com/retvyn/oh-my-notes", "https://github.com/retvyn/oh-my-notes/releases", "https://github.com/retvyn/oh-my-notes/releases/latest", "https://api.github.com/repos/retvyn/oh-my-notes/releases/latest"));
        assert!(crate::update::background_enabled_runtime());
        let with_asset = Manifest::release_link("0.0.2".into(), "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.dmg".into(), "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2".into(), "oh-my-notes-0.0.2-macos-arm64.dmg".into(), "Bug fixes".into());
        assert_eq!(super::update_available_detail(&with_asset).as_deref(), Some("oh-my-notes-0.0.2-macos-arm64.dmg\nBug fixes"));
        let link_only = Manifest::release_link("0.0.2".into(), "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2".into(), "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2".into(), String::new(), String::new());
        assert_eq!(super::update_available_detail(&link_only).as_deref(), Some("github.com/retvyn/oh-my-notes/releases/tag/v0.0.2"));
        let github_pkg = Manifest::github_package("0.0.2".into(), "https://github.com/retvyn/oh-my-notes/releases/download/v0.0.2/oh-my-notes-0.0.2-macos-arm64.zip".into(), 2048, "a".repeat(64), "https://github.com/retvyn/oh-my-notes/releases/tag/v0.0.2".into(), "oh-my-notes-0.0.2-macos-arm64.zip".into(), "Self-update".into());
        assert_eq!(super::update_available_detail(&github_pkg).as_deref(), Some("oh-my-notes-0.0.2-macos-arm64.zip\nSelf-update"));
        let signed = Manifest { version: "0.0.2".into(), url: "https://example.com/pkg.zip".into(), size: 1024, signature: "sig".into(), sha256: String::new(), release_url: String::new(), asset_name: String::new(), notes: String::new() };
        assert_eq!(super::update_available_detail(&signed), None);
    }

    #[test]
    fn note_folder_badges_read_in_both_looks() {
        use crate::themes::space_theme::PalettePage;
        use fdl_core::top_folders::SpaceMeta;
        use gpui::{Hsla, Rgba};
        fn lum(c: Rgba) -> f32 {
            let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
        }
        fn over(c: Hsla, under: Hsla) -> Rgba {
            let (c, u) = (Rgba::from(c), Rgba::from(under));
            let m = |v: f32, w: f32| w + (v - w) * c.a;
            Rgba { r: m(c.r, u.r), g: m(c.g, u.g), b: m(c.b, u.b), a: 1. }
        }
        fn contrast(a: Rgba, b: Rgba) -> f32 {
            let (la, lb) = (lum(a), lum(b));
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        }
        let check = |label: &str, meta: &SpaceMeta, missing: bool, dark: bool, min_cr: f32| {
            crate::theme::with_dark(dark, || {
                let card = crate::design::color::card();
                let (bg, fg, rim) = super::note_folder_badge_colors(meta, missing, dark);
                let fill = over(bg, card);
                let ink = over(fg, fill.into());
                let cr = contrast(ink, fill);
                assert!(cr >= min_cr, "{label} dark={dark}: fg/bg contrast {cr:.2} < {min_cr}");
                let card_rgba = Rgba::from(card);
                let tile_diff = (fill.r - card_rgba.r).abs() + (fill.g - card_rgba.g).abs() + (fill.b - card_rgba.b).abs();
                assert!(tile_diff >= 0.06, "{label} dark={dark}: tile blends into card (diff={tile_diff:.3})");
                let edge = over(rim, card);
                let rim_diff = (edge.r - card_rgba.r).abs() + (edge.g - card_rgba.g).abs() + (edge.b - card_rgba.b).abs();
                assert!(rim_diff >= 0.06, "{label} dark={dark}: border blends into card (diff={rim_diff:.3})");
            });
        };
        let default_meta = SpaceMeta::default();
        for dark in [false, true] {
            check("default", &default_meta, false, dark, 4.5);
            check("missing", &default_meta, true, dark, 3.8);
            crate::theme::with_dark(dark, || {
                assert_eq!(super::note_folder_badge_colors(&default_meta, false, dark),
                    (if dark { crate::design::color::accent() } else { crate::design::color::muted() }, crate::design::color::secondary_foreground(), crate::design::color::border()));
            });
            for page in PalettePage::ALL {
                for i in 0..9 {
                    let id = page.swatch_id(i);
                    check(&id, &SpaceMeta { space_color: Some(id.clone()), ..Default::default() }, false, dark, 4.5);
                }
            }
            for hex in ["#FFFFFF", "#FEFBFA", "#FFF9E5", "#000000", "#1A1A1A", "#6CBAD9"] {
                check(hex, &SpaceMeta { space_color: Some(hex.into()), space_appearance: Some("dark".into()), ..Default::default() }, false, dark, 4.5);
            }
        }
    }
}
