use std::path::{Path, PathBuf};
use std::sync::Mutex;

static ACCOUNT: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

pub fn set_account(a: Option<(String, Option<String>)>) {
    let mut cur = ACCOUNT.lock().unwrap();
    if *cur == a { return }
    *cur = a;
    drop(cur);
    sync_person();
}

fn account() -> Option<(String, Option<String>)> { ACCOUNT.lock().unwrap().clone() }

pub fn account_name() -> Option<String> { account().map(|a| a.0).filter(|n| !n.trim().is_empty()) }
pub fn account_picture() -> Option<String> { account().and_then(|a| a.1) }

pub fn chosen_name() -> Option<String> {
    let own = crate::settings::prefs().profile_name.trim().to_string();
    if own.is_empty() { account_name() } else { Some(own) }
}

pub fn name() -> String { chosen_name().unwrap_or_else(fdl_core::comments::system_author) }

pub fn own_picture() -> Option<String> {
    let f = crate::settings::prefs().profile_avatar;
    if f.is_empty() { return None }
    let p = dir().join(f);
    p.is_file().then(|| p.to_string_lossy().into_owned())
}

pub fn picture() -> Option<String> { own_picture().or_else(account_picture) }

pub fn picture_of(author: &str) -> Option<String> { (author.trim() == name()).then(picture).flatten() }

pub fn sync_person() { fdl_core::writers::set_person(chosen_name()) }

fn dir() -> PathBuf { fdl_core::store::Store::settings_dir() }

pub fn image_size(path: &Path) -> Option<(u32, u32)> { image::image_dimensions(path).ok().filter(|(w, h)| *w > 0 && *h > 0) }

const SIDE: u32 = 512;

pub fn save_avatar(src: &Path, x: f32, y: f32, side: f32) -> anyhow::Result<String> {
    let img = image::ImageReader::open(src)?.with_guessed_format()?.decode()?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let side = side.min(w).min(h).max(1.);
    let (x, y) = (x.clamp(0., w - side), y.clamp(0., h - side));
    let cut = img.crop_imm(x.round() as u32, y.round() as u32, side.round() as u32, side.round() as u32);
    let out = cut.resize_exact(SIDE.min(side.round() as u32).max(1), SIDE.min(side.round() as u32).max(1), image::imageops::FilterType::Lanczos3).to_rgba8();
    let name = format!("avatar-{}.png", fdl_core::time::now_ms());
    let d = dir();
    std::fs::create_dir_all(&d)?;
    let tmp = d.join(format!("{name}.part"));
    out.save_with_format(&tmp, image::ImageFormat::Png)?;
    std::fs::rename(&tmp, d.join(&name))?;
    remove_old(Some(&name));
    Ok(name)
}

pub fn remove_old(keep: Option<&str>) {
    let Ok(rd) = std::fs::read_dir(dir()) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with("avatar-") && Some(n.as_str()) != keep { let _ = std::fs::remove_file(e.path()); }
    }
}
