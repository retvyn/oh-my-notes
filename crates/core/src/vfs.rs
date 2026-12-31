use std::io;
use std::path::{Path, PathBuf};

pub use std::fs::*;

pub fn write<P: AsRef<Path>, C: AsRef<[u8]>>(p: P, contents: C) -> io::Result<()> {
    crate::lock::write_preserving_lock(p.as_ref(), contents.as_ref())?;
    crate::writers::saw(crate::writers::Op::Write(p.as_ref().to_path_buf()));
    Ok(())
}
pub fn copy<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<u64> {
    let n = std::fs::copy(from, to.as_ref())?;
    crate::writers::saw(crate::writers::Op::Write(to.as_ref().to_path_buf()));
    Ok(n)
}
pub fn rename<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
    crate::lock::rename_preserving_lock(from.as_ref(), to.as_ref())?;
    crate::writers::saw(crate::writers::Op::Rename(from.as_ref().to_path_buf(), to.as_ref().to_path_buf()));
    Ok(())
}
pub fn remove_file<P: AsRef<Path>>(p: P) -> io::Result<()> {
    crate::lock::remove_file_preserving_lock(p.as_ref())?;
    crate::writers::saw(crate::writers::Op::Remove(p.as_ref().to_path_buf()));
    Ok(())
}
pub fn remove_dir_all<P: AsRef<Path>>(p: P) -> io::Result<()> {
    crate::lock::remove_dir_all_unmarking(p.as_ref())?;
    crate::writers::saw(crate::writers::Op::Remove(p.as_ref().to_path_buf()));
    Ok(())
}

pub fn sync_all(file: &File) -> io::Result<()> {
    #[cfg(all(test, target_vendor = "apple"))]
    {
        use std::os::fd::AsRawFd;
        unsafe extern "C" { fn fsync(fd: i32) -> i32; }
        if unsafe { fsync(file.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
    #[cfg(not(all(test, target_vendor = "apple")))]
    file.sync_all()
}

pub fn metadata_is_dataless(md: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        md.st_flags() & SF_DATALESS != 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = md;
        false
    }
}

#[cfg(test)]
pub(crate) fn is_test_dataless(path: &Path) -> bool {
    DATALESS.with(|d| d.borrow().iter().any(|p| p == path))
}

pub fn is_dataless(path: &Path) -> bool {
    #[cfg(test)]
    if is_test_dataless(path) { return true }
    #[cfg(target_os = "macos")]
    {
        std::fs::symlink_metadata(path).is_ok_and(|m| metadata_is_dataless(&m))
    }
    #[cfg(not(target_os = "macos"))]
    { let _ = path; false }
}

#[cfg(test)]
thread_local! {
    static DATALESS: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub fn set_dataless(path: &Path, on: bool) {
    DATALESS.with(|d| { let mut d = d.borrow_mut(); d.retain(|p| p != path); if on { d.push(path.to_path_buf()); } });
}

pub trait PathExt {
    fn fs_exists(&self) -> bool;
    fn fs_try_exists(&self) -> io::Result<bool>;
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
    fn fs_metadata(&self) -> io::Result<Metadata>;
    fn fs_symlink_metadata(&self) -> io::Result<Metadata>;
    fn fs_canonicalize(&self) -> io::Result<PathBuf>;
    fn fs_read_dir(&self) -> io::Result<ReadDir>;
    fn fs_is_absolute(&self) -> bool;
}

impl PathExt for Path {
    fn fs_exists(&self) -> bool { metadata(self).is_ok() }
    fn fs_try_exists(&self) -> io::Result<bool> {
        match metadata(self) { Ok(_) => Ok(true), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false), Err(e) => Err(e) }
    }
    fn fs_is_dir(&self) -> bool { metadata(self).map(|m| m.is_dir()).unwrap_or(false) }
    fn fs_is_file(&self) -> bool { metadata(self).map(|m| m.is_file()).unwrap_or(false) }
    fn fs_metadata(&self) -> io::Result<Metadata> { metadata(self) }
    fn fs_symlink_metadata(&self) -> io::Result<Metadata> { symlink_metadata(self) }
    fn fs_canonicalize(&self) -> io::Result<PathBuf> { canonicalize(self) }
    fn fs_read_dir(&self) -> io::Result<ReadDir> { read_dir(self) }
    fn fs_is_absolute(&self) -> bool { self.is_absolute() }
}

pub trait KindExt {
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
}
impl KindExt for Metadata {
    fn fs_is_dir(&self) -> bool { self.is_dir() }
    fn fs_is_file(&self) -> bool { self.is_file() }
}
impl KindExt for FileType {
    fn fs_is_dir(&self) -> bool { self.is_dir() }
    fn fs_is_file(&self) -> bool { self.is_file() }
}

pub fn temp_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(cache) = crate::app_dirs::cache() {
        let tmp = cache.join("tmp");
        let _ = std::fs::create_dir_all(&tmp);
        return tmp;
    }
    std::env::temp_dir()
}

pub struct TestDir { root: PathBuf, path: PathBuf, owned: bool }
impl TestDir {
    pub fn new(prefix: &str) -> TestDir {
        let root = temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
        create_dir_all(&root).expect("test folder");
        TestDir { path: root.clone(), root, owned: true }
    }
    pub fn inside(prefix: &str, name: &str) -> TestDir { let mut d = TestDir::new(prefix); d.path = d.root.join(name); d }
    pub fn adopt(path: impl Into<PathBuf>) -> TestDir { let root = path.into(); TestDir { path: root.clone(), root, owned: true } }
    pub fn alias(path: impl Into<PathBuf>) -> TestDir { let root = path.into(); TestDir { path: root.clone(), root, owned: false } }
    pub fn canonical(mut self) -> TestDir {
        if let Ok(p) = std::fs::canonicalize(&self.path) { self.path = crate::top_folders::plain(p); }
        self
    }
    pub fn path(&self) -> &Path { &self.path }
}
impl std::ops::Deref for TestDir { type Target = Path; fn deref(&self) -> &Path { &self.path } }
impl AsRef<Path> for TestDir { fn as_ref(&self) -> &Path { &self.path } }
impl AsRef<std::ffi::OsStr> for TestDir { fn as_ref(&self) -> &std::ffi::OsStr { self.path.as_os_str() } }
impl Drop for TestDir {
    fn drop(&mut self) {
        if !self.owned { return }
        if crate::app_dirs::env_os("OH_MY_NOTES_KEEP_TEST_DIRS", "OH_MY_NOTE_KEEP_TEST_DIRS").is_some_and(|v| v == "1") { eprintln!("kept test folder {}", self.root.display()); return }
        crate::objects::settle(&self.root);
        crate::lock::unmark_under(&self.root);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn process_id() -> u32 { std::process::id() }

pub fn file_times(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let secs = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs());
    let modified = m.modified().ok().and_then(secs)?;
    let made = m.created().ok().and_then(secs).unwrap_or(modified).min(modified);
    Some((made, modified))
}

pub fn made_time(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok()?.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

pub fn set_modified(path: &Path, secs: u64) -> io::Result<()> {
    std::fs::File::options().write(true).open(path)?.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

pub fn modified_ms(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

pub fn set_modified_ms(path: &Path, ms: u64) -> io::Result<()> {
    std::fs::File::options().write(true).open(path)?.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms))
}
