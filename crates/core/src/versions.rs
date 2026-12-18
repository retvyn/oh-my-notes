use crate::vfs::PathExt as _;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const DEFAULT_RETENTION_DAYS: u32 = 0;
pub const RETENTION_CHOICES: &[u32] = &[0, 7, 30, 90, 180, 365];
pub const DAY_MS: u64 = 86_400_000;
pub const MIN_INTERVAL: u64 = 300;

pub fn default_history_retention_days() -> u32 { DEFAULT_RETENTION_DAYS }
pub fn retention_cutoff_ms(now_ms: u64, retention_days: u32) -> Option<u64> {
    (retention_days > 0).then(|| now_ms.saturating_sub((retention_days as u64).saturating_mul(DAY_MS)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub ms: u64,
    pub size: u64,
    pub label: Option<String>,
}

pub const MAX_LABEL: usize = 40;

fn history_dir(omn_dir: &Path) -> PathBuf { omn_dir.join("history") }
fn trash_dir(omn_dir: &Path) -> PathBuf { omn_dir.join("history-trash") }
fn base(omn_dir: &Path, trashed: bool) -> PathBuf { if trashed { trash_dir(omn_dir) } else { history_dir(omn_dir) } }

fn label_path(dir: &Path, name: &str) -> PathBuf { dir.join(format!("{name}.name")) }

fn label_of(dir: &Path, name: &str) -> Option<String> {
    let text = crate::vfs::read_to_string(label_path(dir, name)).ok()?;
    let label = text.lines().next().unwrap_or("").trim().to_string();
    (!label.is_empty()).then_some(label)
}

pub fn set_label(omn_dir: &Path, id: &str, name: &str, label: Option<&str>, trashed: bool) -> Result<()> {
    anyhow::ensure!(safe_name(name), "无效的历史版本文件名");
    let dir = base(omn_dir, trashed).join(id);
    let path = label_path(&dir, name);
    let text: String = label.unwrap_or("").lines().next().unwrap_or("").trim().chars().take(MAX_LABEL).collect();
    if text.is_empty() {
        match crate::vfs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    } else {
        crate::vfs::create_dir_all(&dir)?;
        crate::store::write_atomic(&path, text.as_bytes())
    }
}

pub fn stamp(name: &str) -> Option<u64> { name.split_once('-')?.0.parse().ok() }

fn safe_name(name: &str) -> bool {
    !name.contains('/') && !name.contains('\\') && !name.contains("..")
        && stamp(name).is_some()
        && (name.ends_with(".xml") || name.ends_with(".md") || name.ends_with(".sqlite"))
}

pub fn path(omn_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<PathBuf> {
    anyhow::ensure!(safe_name(name), "无效的历史版本文件名");
    Ok(base(omn_dir, trashed).join(id).join(name))
}

pub fn read_bytes(omn_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<Vec<u8>> {
    crate::vfs::read(path(omn_dir, id, name, trashed)?).with_context(|| format!("读取历史版本 {name} 失败"))
}

fn is_label(name: &str) -> bool { name.ends_with(".name") && safe_name(name.trim_end_matches(".name")) }

pub fn list(omn_dir: &Path, id: &str, trashed: bool) -> Vec<Version> {
    let mut out = vec![];
    let dir = base(omn_dir, trashed).join(id);
    let Ok(entries) = crate::vfs::read_dir(&dir) else { return out };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(ms) = stamp(&name) else { continue };
        if !safe_name(&name) { continue }
        let size = e.metadata().map_or(0, |m| m.len());
        let label = label_of(&dir, &name);
        out.push(Version { name, ms, size, label });
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

pub fn read(omn_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<String> {
    anyhow::ensure!(safe_name(name), "无效的历史版本文件名");
    crate::vfs::read_to_string(base(omn_dir, trashed).join(id).join(name))
        .with_context(|| format!("读取历史版本 {name} 失败"))
}

pub fn snapshot(omn_dir: &Path, id: &str, ext: &str, previous: &str, ms: u64, retention_days: u32, force: bool) -> Result<()> {
    if ext != "xml" && ext != "md" { return Ok(()) }
    snapshot_bytes(omn_dir, id, ext, previous.as_bytes(), ms, retention_days, force)
}

pub fn snapshot_bytes(omn_dir: &Path, id: &str, ext: &str, previous: &[u8], mut ms: u64, retention_days: u32, force: bool) -> Result<()> {
    if (previous.is_empty() && ext != "md") || !matches!(ext, "xml" | "md" | "sqlite") { return Ok(()) }
    let mut versions = list(omn_dir, id, false);
    if let Some(last) = versions.first() {
        if read_bytes(omn_dir, id, &last.name, false).is_ok_and(|s| s == previous) { return Ok(()) }
        if !force && ms.saturating_sub(last.ms) < MIN_INTERVAL * 1000 { return Ok(()) }
        ms = ms.max(last.ms.saturating_add(1));
    }
    let dir = history_dir(omn_dir).join(id);
    crate::vfs::create_dir_all(&dir)?;
    let name = format!("{ms:013}-{}.{ext}", &uuid::Uuid::new_v4().to_string()[..8]);
    crate::store::write_atomic(&dir.join(&name), previous)?;
    versions.insert(0, Version { name, ms, size: previous.len() as u64, label: None });
    trim_age(&dir, &mut versions, retention_days, ms);
    Ok(())
}

pub fn prune(omn_dir: &Path, retention_days: u32, now_ms: u64) -> usize {
    if retention_cutoff_ms(now_ms, retention_days).is_none() { return 0 }
    let mut removed = 0;
    for trashed in [false, true] {
        let root = base(omn_dir, trashed);
        let Ok(dirs) = crate::vfs::read_dir(&root) else { continue };
        for d in dirs.flatten() {
            let id = d.file_name().to_string_lossy().into_owned();
            let mut versions = list(omn_dir, &id, trashed);
            if versions.is_empty() { continue }
            removed += trim_age(&root.join(&id), &mut versions, retention_days, now_ms);
        }
    }
    removed
}

fn trim_age(dir: &Path, versions: &mut Vec<Version>, retention_days: u32, now_ms: u64) -> usize {
    let Some(cutoff) = retention_cutoff_ms(now_ms, retention_days) else { return 0 };
    let mut removed = 0;
    let mut kept = Vec::with_capacity(versions.len());
    for (i, v) in versions.drain(..).enumerate() {
        if i == 0 || v.ms >= cutoff || v.label.is_some() {
            kept.push(v);
        } else {
            let _ = crate::vfs::remove_file(label_path(dir, &v.name));
            if crate::vfs::remove_file(dir.join(&v.name)).is_ok() { removed += 1 }
        }
    }
    *versions = kept;
    if versions.is_empty() { let _ = crate::vfs::remove_dir(dir); }
    removed
}

pub fn usage(omn_dir: &Path) -> (usize, u64) {
    let (mut n, mut bytes) = (0, 0);
    for root in [history_dir(omn_dir), trash_dir(omn_dir)] {
        let Ok(dirs) = crate::vfs::read_dir(root) else { continue };
        for d in dirs.flatten() {
            let Ok(files) = crate::vfs::read_dir(d.path()) else { continue };
            for f in files.flatten() {
                if stamp(&f.file_name().to_string_lossy()).is_none() { continue }
                n += 1;
                bytes += f.metadata().map_or(0, |m| m.len());
            }
        }
    }
    (n, bytes)
}

pub fn clear(omn_dir: &Path) -> Result<()> {
    for root in [history_dir(omn_dir), trash_dir(omn_dir)] {
        match crate::vfs::remove_dir_all(&root) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("清除 {} 失败", root.display())),
            _ => {}
        }
    }
    Ok(())
}

fn move_dir(src: &Path, dst: &Path) {
    if !src.fs_is_dir() { return }
    if crate::vfs::create_dir_all(dst).is_err() { return }
    let Ok(entries) = crate::vfs::read_dir(src) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if safe_name(&name) || is_label(&name) { let _ = crate::vfs::rename(e.path(), dst.join(name.as_ref())); }
    }
    let _ = crate::vfs::remove_dir(src);
}

pub fn move_to_trash(omn_dir: &Path, id: &str) {
    move_dir(&history_dir(omn_dir).join(id), &trash_dir(omn_dir).join(id));
}

pub fn restore_from_trash(omn_dir: &Path, id: &str) {
    move_dir(&trash_dir(omn_dir).join(id), &history_dir(omn_dir).join(id));
}

pub fn rename(omn_dir: &Path, old: &str, new: &str) {
    move_dir(&history_dir(omn_dir).join(old), &history_dir(omn_dir).join(new));
}

pub fn purge(omn_dir: &Path, id: &str) {
    let dir = trash_dir(omn_dir).join(id);
    let Ok(entries) = crate::vfs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if safe_name(&name) || is_label(&name) { let _ = crate::vfs::remove_file(e.path()); }
    }
    let _ = crate::vfs::remove_dir(&dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> crate::vfs::TestDir {
        let d = crate::vfs::TestDir::new("omn-versions");
        crate::vfs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn forced_snapshots_in_one_millisecond_keep_their_order() {
        let omn_dir = lib();
        let ms = 1_700_000_000_000;
        for i in 0..5 { snapshot(&omn_dir, "a", "xml", &format!("body {i}"), ms, 0, true).unwrap(); }
        let v = list(&omn_dir, "a", false);
        let bodies: Vec<String> = v.iter().map(|x| read(&omn_dir, "a", &x.name, false).unwrap()).collect();
        assert_eq!(bodies, ["body 4", "body 3", "body 2", "body 1", "body 0"]);
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn unlimited_retention_keeps_every_snapshot_without_count_cap() {
        let omn_dir = lib();
        let base = 1_700_000_000_000;
        for i in 0..45u64 {
            let text = format!("body {i}");
            snapshot(&omn_dir, "a", "xml", &text, base + i * 10 * DAY_MS, 0, true).unwrap();
        }
        let v = list(&omn_dir, "a", false);
        assert_eq!(v.len(), 45);
        assert_eq!(read(&omn_dir, "a", &v[0].name, false).unwrap(), "body 44");
        assert_eq!(read(&omn_dir, "a", &v[44].name, false).unwrap(), "body 0");
        snapshot(&omn_dir, "a", "xml", "body 44", base + 45 * 10 * DAY_MS, 0, false).unwrap();
        snapshot(&omn_dir, "a", "xml", "body 44", base + 46 * 10 * DAY_MS, 0, true).unwrap();
        assert_eq!(list(&omn_dir, "a", false).len(), 45);
        assert_eq!(prune(&omn_dir, 0, base + 1000 * DAY_MS), 0);
        assert_eq!(list(&omn_dir, "a", false).len(), 45);
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn finite_retention_prunes_older_unnamed_snapshots_and_keeps_newest_and_named() {
        let omn_dir = lib();
        let now = 1_700_000_000_000 + 60 * DAY_MS;
        snapshot(&omn_dir, "a", "xml", "oldest-40d", now - 40 * DAY_MS, 0, true).unwrap();
        snapshot(&omn_dir, "a", "xml", "named-35d", now - 35 * DAY_MS, 0, true).unwrap();
        let named = list(&omn_dir, "a", false)[0].name.clone();
        set_label(&omn_dir, "a", &named, Some("里程碑"), false).unwrap();
        snapshot(&omn_dir, "a", "xml", "expired-10d", now - 10 * DAY_MS, 0, true).unwrap();
        snapshot(&omn_dir, "a", "xml", "recent-3d", now - 3 * DAY_MS, 0, true).unwrap();
        snapshot(&omn_dir, "idle", "xml", "idle-50d", now - 50 * DAY_MS, 0, true).unwrap();
        snapshot(&omn_dir, "idle", "xml", "idle-40d", now - 40 * DAY_MS, 0, true).unwrap();
        assert_eq!(prune(&omn_dir, 7, now), 3);
        let a_bodies: Vec<String> = list(&omn_dir, "a", false).iter().map(|x| read(&omn_dir, "a", &x.name, false).unwrap()).collect();
        assert_eq!(a_bodies, ["recent-3d", "named-35d"]);
        let idle_bodies: Vec<String> = list(&omn_dir, "idle", false).iter().map(|x| read(&omn_dir, "idle", &x.name, false).unwrap()).collect();
        assert_eq!(idle_bodies, ["idle-40d"]);
        snapshot(&omn_dir, "a", "xml", "fresh", now + 20 * DAY_MS, 7, true).unwrap();
        let a_after: Vec<String> = list(&omn_dir, "a", false).iter().map(|x| read(&omn_dir, "a", &x.name, false).unwrap()).collect();
        assert_eq!(a_after, ["fresh", "named-35d"]);
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn table_files_keep_byte_snapshots() {
        let omn_dir = lib();
        let ms = 1_700_000_000_000;
        let a = [0u8, 1, 2, 255];
        snapshot_bytes(&omn_dir, "t", "sqlite", &a, ms, 0, true).unwrap();
        snapshot_bytes(&omn_dir, "t", "sqlite", &a, ms + 1, 0, true).unwrap();
        snapshot_bytes(&omn_dir, "t", "sqlite", &[9u8, 9], ms + 2, 0, true).unwrap();
        let v = list(&omn_dir, "t", false);
        assert_eq!(v.len(), 2);
        assert!(v[0].name.ends_with(".sqlite"));
        assert_eq!(read_bytes(&omn_dir, "t", &v[1].name, false).unwrap(), a);
        assert!(path(&omn_dir, "t", "../x.sqlite", false).is_err());
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn empty_markdown_creation_snapshot_is_recorded() {
        let omn_dir = lib();
        let ms = 1_700_000_000_000;
        snapshot(&omn_dir, "m", "md", "", ms, 0, true).unwrap();
        snapshot(&omn_dir, "m", "md", "# Hello", ms + 1000, 0, true).unwrap();
        let v = list(&omn_dir, "m", false);
        assert_eq!(v.len(), 2);
        assert_eq!(read(&omn_dir, "m", &v[1].name, false).unwrap(), "");
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn autosave_throttles_within_the_interval() {
        let omn_dir = lib();
        let ms = 1_700_000_000_000;
        snapshot(&omn_dir, "a", "xml", "one", ms, 0, false).unwrap();
        snapshot(&omn_dir, "a", "xml", "two", ms + 1_000, 0, false).unwrap();
        assert_eq!(list(&omn_dir, "a", false).len(), 1);
        snapshot(&omn_dir, "a", "xml", "three", ms + MIN_INTERVAL * 1000, 0, false).unwrap();
        assert_eq!(list(&omn_dir, "a", false).len(), 2);
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn history_follows_the_document_through_the_trash() {
        let omn_dir = lib();
        snapshot(&omn_dir, "a", "xml", "one", 1_700_000_000_000, 0, true).unwrap();
        move_to_trash(&omn_dir, "a");
        assert!(list(&omn_dir, "a", false).is_empty());
        assert_eq!(list(&omn_dir, "a", true).len(), 1);
        restore_from_trash(&omn_dir, "a");
        assert_eq!(list(&omn_dir, "a", false).len(), 1);
        move_to_trash(&omn_dir, "a");
        purge(&omn_dir, "a");
        assert!(list(&omn_dir, "a", true).is_empty());
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }

    #[test]
    fn names_are_validated_and_cutoffs_computed() {
        assert!(safe_name("1700000000000-abcd1234.xml"));
        assert!(!safe_name("../index.json"));
        assert!(!safe_name("1700000000000-abcd1234.txt"));
        assert_eq!(default_history_retention_days(), 0);
        assert_eq!(retention_cutoff_ms(1_700_000_000_000, 0), None);
        assert_eq!(retention_cutoff_ms(10 * DAY_MS, 7), Some(3 * DAY_MS));
        assert_eq!(retention_cutoff_ms(DAY_MS, 7), Some(0));
    }

    #[test]
    fn labels_stick_to_their_snapshot_through_trash_and_retention() {
        let omn_dir = lib();
        let base = 1_700_000_000_000;
        snapshot(&omn_dir, "a", "xml", "one", base, 0, true).unwrap();
        let v = list(&omn_dir, "a", false);
        assert_eq!(v[0].label, None);
        set_label(&omn_dir, "a", &v[0].name, Some("投稿前"), false).unwrap();
        assert_eq!(list(&omn_dir, "a", false)[0].label.as_deref(), Some("投稿前"));
        assert_eq!(list(&omn_dir, "a", false).len(), 1);
        set_label(&omn_dir, "a", &v[0].name, Some("  "), false).unwrap();
        assert_eq!(list(&omn_dir, "a", false)[0].label, None);
        set_label(&omn_dir, "a", &v[0].name, Some("旧稿"), false).unwrap();
        snapshot(&omn_dir, "a", "xml", "two", base + 20 * DAY_MS, 7, true).unwrap();
        let v = list(&omn_dir, "a", false);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].label.as_deref(), Some("旧稿"));
        set_label(&omn_dir, "a", &v[0].name, Some("最新"), false).unwrap();
        move_to_trash(&omn_dir, "a");
        assert_eq!(list(&omn_dir, "a", true)[0].label.as_deref(), Some("最新"));
        restore_from_trash(&omn_dir, "a");
        assert_eq!(list(&omn_dir, "a", false)[0].label.as_deref(), Some("最新"));
        move_to_trash(&omn_dir, "a");
        purge(&omn_dir, "a");
        assert!(list(&omn_dir, "a", true).is_empty());
        crate::vfs::remove_dir_all(&omn_dir).unwrap();
    }
}
