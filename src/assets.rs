use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub fn get(path: &str) -> Option<&'static [u8]> { FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| *b) }

pub fn all() -> impl Iterator<Item = (&'static str, &'static [u8])> { FILES.iter().copied() }

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with(crate::board::render::SVG_PREFIX) {
            return Ok(crate::board::render::svg_asset(path).map(Cow::Owned));
        }
        if path.starts_with(crate::editor::math::SVG_PREFIX) {
            return Ok(crate::editor::math::svg_asset(path).map(Cow::Owned));
        }
        Ok(get(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(all().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(p.to_string())).collect())
    }
}
