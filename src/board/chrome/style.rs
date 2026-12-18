use gpui::{Hsla, Rgba};

fn dark() -> bool { crate::theme::dark() }
pub fn hex(c: u32) -> Hsla { Rgba { r: (c >> 16 & 0xff) as f32 / 255., g: (c >> 8 & 0xff) as f32 / 255., b: (c & 0xff) as f32 / 255., a: 1. }.into() }
fn pick(light: u32, dark_: u32) -> Hsla { hex(if dark() { dark_ } else { light }) }

pub const UI_FONT: &str = "Assistant";

pub const PADDING: f32 = crate::app::HEADER_INSET_L;
pub const TOP_PADDING: f32 = 0.;

pub fn selection() -> Hsla { pick(0x6965db, 0xb4b0ff) }
