include!(concat!(env!("OUT_DIR"), "/guides.rs"));
pub mod zh { include!(concat!(env!("OUT_DIR"), "/guides_zh.rs")); }

pub const ASSETS: &str = ".assets/guides/";

pub fn files(chinese: bool) -> Vec<(&'static str, &'static [u8])> {
    let (en, zh) = bundled();
    let en = en.iter().chain(PICTURES.get().map_or(&[][..], Vec::as_slice));
    if !chinese { return en.copied().collect(); }
    zh.iter().chain(en.filter(|(n, _)| n.starts_with(".assets/"))).copied().collect()
}

type Files = Vec<(&'static str, &'static [u8])>;
static LATE: std::sync::OnceLock<(Files, Files)> = std::sync::OnceLock::new();
pub fn set_late(en: Files, zh: Files) { let _ = LATE.set((en, zh)); }
static PICTURES: std::sync::OnceLock<Files> = std::sync::OnceLock::new();
pub fn set_pictures(p: Files) { let _ = PICTURES.set(p); }
pub fn picture(rel: &str) -> Option<&'static [u8]> { PICTURES.get()?.iter().find(|(n, _)| *n == rel).map(|(_, b)| *b) }
fn bundled() -> (&'static [(&'static str, &'static [u8])], &'static [(&'static str, &'static [u8])]) {
    LATE.get().map_or((FILES, zh::FILES), |(en, zh)| (en.as_slice(), zh.as_slice()))
}

pub fn folder_name(chinese: bool) -> &'static str { if chinese { "Oh My Notes 指南" } else { "Oh My Notes Guide" } }
