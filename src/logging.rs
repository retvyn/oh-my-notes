use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();
static OPENED: OnceLock<PathBuf> = OnceLock::new();

fn dir_from(env_log: Option<&std::ffi::OsStr>, env_home: Option<&std::ffi::OsStr>) -> PathBuf {
    if let Some(d) = env_log.filter(|s| !s.is_empty()) { return PathBuf::from(d) }
    if let Some(h) = env_home.filter(|s| !s.is_empty()) { return PathBuf::from(h).join(".ohmynote").join("logs") }
    #[cfg(target_os = "macos")]
    let base = dirs::home_dir().map(|h| h.join("Library").join("Logs").join("oh-my-notes"));
    #[cfg(not(target_os = "macos"))]
    let base = fdl_core::app_dirs::data_local().map(|d| d.join(fdl_core::app_dirs::APP_DIR).join("logs"));
    base.unwrap_or_else(|| fdl_core::vfs::temp_dir().join("oh-my-notes-logs"))
}

pub fn dir() -> PathBuf {
    let env_log = fdl_core::app_dirs::env_os("OH_MY_NOTES_LOG_DIR", "OH_MY_NOTE_LOG_DIR");
    let env_home = fdl_core::app_dirs::env_os("OH_MY_NOTES_HOME", "OH_MY_NOTE_HOME");
    dir_from(env_log.as_deref(), env_home.as_deref())
}

pub fn path() -> PathBuf { OPENED.get().cloned().unwrap_or_else(|| dir().join("oh-my-notes.log")) }

#[cfg(windows)]
pub fn append(line: &str) {
    let secs = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path()) { let _ = writeln!(f, "[{secs}] {line}"); }
}

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool { m.level() <= log::Level::Warn || m.target().starts_with("oh_my_notes") }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) && !(r.level() == log::Level::Warn && r.args().to_string().contains(crate::fonts::NO_SUCH_FAMILY)) { write(&format!("{} {}: {}", r.level(), r.target(), r.args())); }
    }
    fn flush(&self) {}
}

pub fn init() {
    let open = |dir: PathBuf| -> std::io::Result<File> {
        std::fs::create_dir_all(&dir)?;
        let p = dir.join("oh-my-notes.log");
        let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 1 << 20);
        if big { let _ = std::fs::rename(&p, dir.join("oh-my-notes.old.log")); }
        let f = OpenOptions::new().create(true).append(true).open(&p)?;
        let _ = OPENED.set(p);
        Ok(f)
    };
    if let Ok(f) = open(dir()).or_else(|_| open(fdl_core::vfs::temp_dir().join("oh-my-notes-logs"))) { let _ = FILE.set(Mutex::new(f)); }
    let _ = log::set_logger(&Logger).map(|()| log::set_max_level(log::LevelFilter::Info));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("PANIC {info}\n{}\n{}", std::backtrace::Backtrace::force_capture(), frames()));
        default(info);
    }));
    crate::crash::install();
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    write(&format!("start Oh My Notes {} ({exe})", env!("CARGO_PKG_VERSION")));
}

fn frames() -> String {
    use std::ffi::c_void;
    let mut ips = [std::ptr::null_mut::<c_void>(); 64];
    #[cfg(unix)]
    let (n, base) = {
        #[repr(C)] struct DlInfo { fname: *const i8, fbase: *mut c_void, sname: *const i8, saddr: *mut c_void }
        unsafe extern "C" { fn dladdr(addr: *const c_void, info: *mut DlInfo) -> i32; }
        let mut info = DlInfo { fname: std::ptr::null(), fbase: std::ptr::null_mut(), sname: std::ptr::null(), saddr: std::ptr::null_mut() };
        unsafe { dladdr(frames as *const c_void, &mut info) };
        (stack(&mut ips), info.fbase)
    };
    #[cfg(windows)]
    let (n, base) = {
        #[link(name = "kernel32")]
        unsafe extern "system" { fn RtlCaptureStackBackTrace(skip: u32, n: u32, buf: *mut *mut c_void, hash: *mut u32) -> u16; fn GetModuleHandleW(name: *const u16) -> *mut c_void; }
        (unsafe { RtlCaptureStackBackTrace(0, 64, ips.as_mut_ptr(), std::ptr::null_mut()) } as usize, unsafe { GetModuleHandleW(std::ptr::null()) })
    };
    let ips: Vec<String> = ips[..n].iter().map(|p| format!("{p:?}")).collect();
    format!("base {base:?} {} frames: {}", std::env::consts::ARCH, ips.join(" "))
}

#[cfg(unix)]
pub(crate) fn stack(ips: &mut [*mut std::ffi::c_void; 64]) -> usize {
    unsafe extern "C" { fn backtrace(buf: *mut *mut std::ffi::c_void, size: i32) -> i32; }
    unsafe { backtrace(ips.as_mut_ptr(), 64) }.max(0) as usize
}

pub fn write(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
    let Some(f) = FILE.get() else { return };
    let Ok(mut f) = f.lock() else { return };
    let secs = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = writeln!(f, "[{secs}] {line}");
    let _ = f.flush();
}

pub fn fatal(what: &str, err: &anyhow::Error) -> ! {
    write(&format!("ERROR {what}: {err:#} (log: {})", path().display()));
    #[cfg(target_os = "windows")]
    {
        let text = format!("{what}\n\n{err:#}\n\n日志 / Log: {}", path().display());
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        #[link(name = "user32")]
        unsafe extern "system" { fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32; }
        unsafe { MessageBoxW(std::ptr::null_mut(), wide(&text).as_ptr(), wide("Oh My Notes").as_ptr(), 0x10); }
    }
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::dir_from;
    use std::ffi::OsStr;
    use std::path::Path;

    #[test]
    fn log_dir_isolates_under_home_and_respects_explicit_override() {
        let explicit = Path::new("/tmp/omn-explicit-logs");
        let home = Path::new("/tmp/omn-temp-home");
        assert_eq!(dir_from(Some(explicit.as_os_str()), Some(home.as_os_str())), explicit);
        assert_eq!(dir_from(Some(OsStr::new("")), Some(home.as_os_str())), home.join(".ohmynote").join("logs"));
        assert_eq!(dir_from(None, Some(home.as_os_str())), home.join(".ohmynote").join("logs"));
    }
}
