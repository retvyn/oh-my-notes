use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const MARKER: &str = "portable.txt";
pub const APP_DIR: &str = "oh-my-notes";
pub const LEGACY_APP_DIR: &str = "oh-my-note";

fn pick_env(primary: Option<OsString>, legacy: Option<OsString>) -> Option<OsString> {
    primary.filter(|v| !v.is_empty()).or_else(|| legacy.filter(|v| !v.is_empty()))
}

pub fn env_os(primary: &str, legacy: &str) -> Option<OsString> {
    pick_env(std::env::var_os(primary), std::env::var_os(legacy))
}

pub fn env_os_any(primary: &str, legacy: &str) -> Option<OsString> {
    std::env::var_os(primary).or_else(|| std::env::var_os(legacy))
}

pub fn env_var(primary: &str, legacy: &str) -> Option<String> {
    std::env::var(primary)
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var(legacy).ok().filter(|v| !v.is_empty()))
}

pub fn home_env() -> Option<PathBuf> {
    env_os("OH_MY_NOTES_HOME", "OH_MY_NOTE_HOME").map(PathBuf::from)
}

pub fn folders_env() -> Option<PathBuf> {
    env_os("OH_MY_NOTES_FOLDERS", "OH_MY_NOTE_FOLDERS").map(PathBuf::from)
}

pub fn portable() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if cfg!(test) { return None }
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        dir.join(MARKER).is_file().then(|| dir.join("data"))
    }).clone()
}

static ANDROID_DIRS: std::sync::OnceLock<(PathBuf, PathBuf, PathBuf)> = std::sync::OnceLock::new();

pub fn set_android_dirs(config: PathBuf, local: PathBuf, cache: PathBuf) {
    let _ = ANDROID_DIRS.set((config, local, cache));
}

pub fn data_local() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some((_, local, _)) = ANDROID_DIRS.get() {
        return Some(local.clone());
    }
    portable().or_else(dirs::data_local_dir)
}

pub fn data_roaming() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some((config, _, _)) = ANDROID_DIRS.get() {
        return Some(config.clone());
    }
    portable().or_else(dirs::data_dir).or_else(dirs::data_local_dir)
}

pub fn cache() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some((_, _, cache)) = ANDROID_DIRS.get() {
        return Some(cache.clone());
    }
    portable().map(|d| d.join("cache")).or_else(dirs::cache_dir)
}

fn copy_missing_tree(from: &Path, to: &Path) {
    let Ok(rd) = std::fs::read_dir(from) else { return };
    let _ = std::fs::create_dir_all(to);
    for e in rd.flatten() {
        let src = e.path();
        let dst = to.join(e.file_name());
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() { continue; }
        if ft.is_dir() {
            copy_missing_tree(&src, &dst);
        } else if ft.is_file() && !dst.exists() {
            let _ = std::fs::copy(&src, &dst);
        }
    }
}

pub(crate) fn migrate_config_tree(from: &Path, to: &Path) {
    if from == to || !from.is_dir() { return; }
    let has_top = ["folders.json", "roots.json", "library.json"].iter().any(|n| from.join(n).is_file());
    let has_settings = from.join("settings").is_dir();
    if !has_top && !has_settings { return; }
    let _ = std::fs::create_dir_all(to);
    for name in ["folders.json", "roots.json", "library.json"] {
        let (src, dst) = (from.join(name), to.join(name));
        if src.is_file() && !dst.exists() { let _ = std::fs::copy(&src, &dst); }
    }
    if has_settings {
        copy_missing_tree(&from.join("settings"), &to.join("settings"));
    }
}

pub(crate) fn migrate_local_tree(from: &Path, to: &Path) {
    if from == to || !from.is_dir() { return; }
    const FILES: &[&str] = &["device.json", "cli-usage.json"];
    const DIRS: &[&str] = &["cloud", "storage-sync", "libraries", "recovery", "fonts", "mirrors", "loose"];
    let has_files = FILES.iter().any(|n| from.join(n).is_file());
    let has_dirs = DIRS.iter().any(|n| from.join(n).is_dir());
    if !has_files && !has_dirs { return; }
    let _ = std::fs::create_dir_all(to);
    for name in FILES {
        let (src, dst) = (from.join(name), to.join(name));
        if src.is_file() && !dst.exists() { let _ = std::fs::copy(&src, &dst); }
    }
    for name in DIRS {
        let src = from.join(name);
        if src.is_dir() {
            copy_missing_tree(&src, &to.join(name));
        }
    }
}

pub fn config_root() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some((config, _, _)) = ANDROID_DIRS.get() {
        return config.clone();
    }
    let dst = data_roaming().unwrap_or_else(crate::vfs::temp_dir).join(APP_DIR);
    static MIGRATED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    MIGRATED.get_or_init(|| {
        if cfg!(test) { return; }
        if let Some(legacy_roaming) = data_roaming().map(|d| d.join(LEGACY_APP_DIR)) && legacy_roaming != dst {
            migrate_config_tree(&legacy_roaming, &dst);
        }
        if portable().is_none() {
            if let Some(local_cur) = data_local().map(|d| d.join(APP_DIR)) && local_cur != dst {
                migrate_config_tree(&local_cur, &dst);
            }
            if let Some(legacy_local) = data_local().map(|d| d.join(LEGACY_APP_DIR)) && legacy_local != dst {
                migrate_config_tree(&legacy_local, &dst);
            }
        }
    });
    dst
}

pub fn local_root() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some((_, local, _)) = ANDROID_DIRS.get() {
        return local.clone();
    }
    let dst = data_local().unwrap_or_else(crate::vfs::temp_dir).join(APP_DIR);
    static MIGRATED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    MIGRATED.get_or_init(|| {
        if cfg!(test) { return; }
        if let Some(legacy) = data_local().map(|d| d.join(LEGACY_APP_DIR)) && legacy != dst {
            migrate_local_tree(&legacy, &dst);
        }
    });
    dst
}

pub fn cache_root() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some((_, _, cache)) = ANDROID_DIRS.get() {
        return cache.clone();
    }
    cache().unwrap_or_else(crate::vfs::temp_dir).join(APP_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_pick_prefers_primary_and_falls_back_to_legacy() {
        assert_eq!(pick_env(Some("new".into()), Some("old".into())), Some("new".into()));
        assert_eq!(pick_env(None, Some("old".into())), Some("old".into()));
        assert_eq!(pick_env(Some("".into()), Some("old".into())), Some("old".into()));
        assert_eq!(pick_env(Some("".into()), Some("".into())), None);
        assert_eq!(pick_env(None, None), None);
    }

    #[test]
    fn migrate_config_tree_copies_missing_without_overwriting() {
        let wrap = crate::vfs::TestDir::new("omn-app-dirs");
        let from = wrap.join("local");
        let to = wrap.join("roaming");
        std::fs::create_dir_all(from.join("settings/themes")).unwrap();
        std::fs::write(from.join("folders.json"), b"{\"v\":1}").unwrap();
        std::fs::write(from.join("settings/preferences.json"), b"{\"lang\":\"zh\"}").unwrap();
        std::fs::write(from.join("settings/shortcuts.json"), b"{\"a\":\"b\"}").unwrap();
        std::fs::write(from.join("settings/themes/custom.css"), b":root{}").unwrap();
        std::fs::create_dir_all(to.join("settings")).unwrap();
        std::fs::write(to.join("settings/preferences.json"), b"{\"lang\":\"en\"}").unwrap();

        migrate_config_tree(&from, &to);

        assert_eq!(std::fs::read(to.join("folders.json")).unwrap(), b"{\"v\":1}");
        assert_eq!(std::fs::read(to.join("settings/preferences.json")).unwrap(), b"{\"lang\":\"en\"}");
        assert_eq!(std::fs::read(to.join("settings/shortcuts.json")).unwrap(), b"{\"a\":\"b\"}");
        assert_eq!(std::fs::read(to.join("settings/themes/custom.css")).unwrap(), b":root{}");
        assert!(from.join("folders.json").is_file());
    }

    #[test]
    fn migrate_local_tree_copies_state_without_overwriting_or_deleting_legacy() {
        let wrap = crate::vfs::TestDir::new("omn-app-dirs-local");
        let from = wrap.join("oh-my-note");
        let to = wrap.join("oh-my-notes");
        std::fs::create_dir_all(from.join("storage-sync")).unwrap();
        std::fs::create_dir_all(from.join("fonts")).unwrap();
        std::fs::write(from.join("device.json"), b"{\"id\":\"old\"}").unwrap();
        std::fs::write(from.join("storage-sync/secrets.json"), b"{\"k\":\"v\"}").unwrap();
        std::fs::write(from.join("fonts/a.ttf"), b"font").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("device.json"), b"{\"id\":\"new\"}").unwrap();

        migrate_local_tree(&from, &to);

        assert_eq!(std::fs::read(to.join("device.json")).unwrap(), b"{\"id\":\"new\"}");
        assert_eq!(std::fs::read(to.join("storage-sync/secrets.json")).unwrap(), b"{\"k\":\"v\"}");
        assert_eq!(std::fs::read(to.join("fonts/a.ttf")).unwrap(), b"font");
        assert!(from.join("storage-sync/secrets.json").is_file());
    }
}
