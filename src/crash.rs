use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

pub fn dir() -> PathBuf {
    if let Some(d) = fdl_core::app_dirs::env_os("OH_MY_NOTES_CRASH_DIR", "OH_MY_NOTE_CRASH_DIR") { return PathBuf::from(d) }
    crate::logging::dir().join("crashes")
}

fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

const CRUMBS: usize = 40;
static RING: [AtomicPtr<(&'static str, &'static str)>; CRUMBS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; CRUMBS];
static NEXT: AtomicUsize = AtomicUsize::new(0);
static INTERNED: std::sync::Mutex<Vec<&'static (&'static str, &'static str)>> = std::sync::Mutex::new(Vec::new());

pub fn crumb(what: &'static str, which: &'static str) {
    let Ok(mut known) = INTERNED.lock() else { return };
    let p = match known.iter().find(|c| c.0 == what && c.1 == which) {
        Some(c) => *c,
        None => { let c: &'static (&'static str, &'static str) = Box::leak(Box::new((what, which))); known.push(c); c }
    };
    drop(known);
    let i = NEXT.fetch_add(1, Ordering::Relaxed) % CRUMBS;
    RING[i].store(p as *const _ as *mut _, Ordering::Release);
}

fn crumbs() -> Vec<String> {
    let n = NEXT.load(Ordering::Acquire);
    (n.saturating_sub(CRUMBS)..n).filter_map(|i| {
        let p = RING[i % CRUMBS].load(Ordering::Acquire);
        (!p.is_null()).then(|| { let (a, b) = unsafe { *p }; if b.is_empty() { a.to_string() } else { format!("{a}.{b}") } })
    }).collect()
}

fn day_bytes(secs: u64) -> [u8; 10] {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = ((doy - (153 * mp + 2) / 5 + 1) as u32, (if mp < 10 { mp + 3 } else { mp - 9 }) as u32);
    let y = (yoe + era * 400 + i64::from(m <= 2)).clamp(0, 9999) as u32;
    [
        b'0' + (y / 1000) as u8, b'0' + ((y / 100) % 10) as u8, b'0' + ((y / 10) % 10) as u8, b'0' + (y % 10) as u8,
        b'-',
        b'0' + (m / 10) as u8, b'0' + (m % 10) as u8,
        b'-',
        b'0' + (d / 10) as u8, b'0' + (d % 10) as u8,
    ]
}

fn day(secs: u64) -> String {
    let b = day_bytes(secs);
    String::from_utf8(b.to_vec()).unwrap_or_default()
}

#[cfg(any(windows, test))]
fn filetime_to_unix_secs(low: u32, high: u32) -> u64 {
    let ticks = ((high as u64) << 32) | (low as u64);
    (ticks / 10_000_000).saturating_sub(11_644_473_600)
}

fn os_major() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" { fn sysctlbyname(name: *const std::ffi::c_char, old: *mut std::ffi::c_void, len: *mut usize, new: *const std::ffi::c_void, newlen: usize) -> i32; }
        let mut buf = [0u8; 32];
        let mut len = buf.len();
        if unsafe { sysctlbyname(c"kern.osproductversion".as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null(), 0) } == 0 {
            return String::from_utf8_lossy(&buf[..len]).split(['.', '\0']).next().unwrap_or("").to_string();
        }
    }
    #[cfg(windows)]
    {
        #[repr(C)] struct Info { size: u32, major: u32, minor: u32, build: u32, platform: u32, csd: [u16; 128] }
        #[link(name = "ntdll")]
        unsafe extern "system" { fn RtlGetVersion(info: *mut Info) -> i32; }
        let mut i = Info { size: std::mem::size_of::<Info>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
        if unsafe { RtlGetVersion(&mut i) } == 0 { return if i.major == 10 && i.build >= 22000 { "11".into() } else { i.major.to_string() } }
    }
    String::new()
}

pub(crate) fn scrub(msg: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    for c in msg.chars() {
        match quote {
            Some(q) => { if c == q { quote = None } continue }
            None if matches!(c, '"' | '`') || (c == '\'' && !out.ends_with(|p: char| p.is_ascii_alphanumeric())) => { quote = Some(c); out.push('…'); continue }
            None => {}
        }
        if !c.is_ascii() || c.is_ascii_control() { if !out.ends_with('…') { out.push('…') } continue }
        out.push(c);
    }
    let words: Vec<String> = out.split(' ').map(|w| {
        let digits = w.chars().filter(char::is_ascii_digit).count();
        if w.contains('/') || w.contains('\\') || w.contains('@') || digits > 4 { "…".to_string() } else { w.to_string() }
    }).collect();
    let s = words.join(" ");
    s.chars().take(300).collect()
}

fn location(file: &str, line: u32, col: u32) -> String {
    let f = file.replace('\\', "/");
    let f = match f.find("/src/").or_else(|| f.find("/vendor/")) { Some(i) if f.starts_with('/') || f.contains(":/") => f[i + 1..].to_string(), _ => f };
    let keep = f.split('/').rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
    format!("{keep}:{line}:{col}")
}

fn frames() -> Vec<(String, u64)> {
    #[cfg(unix)]
    {
        use std::ffi::c_void;
        let mut ips = [std::ptr::null_mut::<c_void>(); 64];
        let n = crate::logging::stack(&mut ips);
        ips[..n].iter().map(|&ip| match unsafe { module_of(ip) } { Some((name, base)) => (name, (ip as u64).wrapping_sub(base as u64)), None => ("?".into(), ip as u64) }).collect()
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        let mut ips = [std::ptr::null_mut::<c_void>(); 64];
        #[link(name = "kernel32")]
        unsafe extern "system" { fn RtlCaptureStackBackTrace(skip: u32, n: u32, buf: *mut *mut c_void, hash: *mut u32) -> u16; }
        let n = unsafe { RtlCaptureStackBackTrace(0, 64, ips.as_mut_ptr(), std::ptr::null_mut()) } as usize;
        ips[..n].iter().map(|&ip| { let mut name = [0u8; 64]; let (len, base) = unsafe { win::module_of(ip, &mut name) }; (clean_module(&String::from_utf8_lossy(&name[..len])), (ip as u64).wrapping_sub(base as u64)) }).collect()
    }
}

#[cfg(unix)]
#[repr(C)]
struct DlInfo { dli_fname: *const std::ffi::c_char, dli_fbase: *mut std::ffi::c_void, dli_sname: *const std::ffi::c_char, dli_saddr: *mut std::ffi::c_void }
#[cfg(unix)]
unsafe extern "C" { fn dladdr(addr: *const std::ffi::c_void, info: *mut DlInfo) -> i32; }

#[cfg(unix)]
unsafe fn module_of(ip: *mut std::ffi::c_void) -> Option<(String, usize)> {
    let mut info: DlInfo = unsafe { std::mem::zeroed() };
    if unsafe { dladdr(ip as *const _, &mut info) } == 0 || info.dli_fname.is_null() { return None }
    let path = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) }.to_string_lossy();
    Some((clean_module(path.rsplit(['/', '\\']).next().unwrap_or("?")), info.dli_fbase as usize))
}

fn clean_module(name: &str) -> String { name.chars().filter(|c| c.is_ascii_alphanumeric() || "._+-".contains(*c)).take(64).collect() }

fn thread_name() -> String {
    let t = std::thread::current();
    match t.name() { Some(n) if n.len() <= 40 && n.chars().all(|c| c.is_ascii_alphanumeric() || " _.:-".contains(c)) => n.to_string(), _ => "other".into() }
}

fn pid() -> u32 { std::process::id() }

fn new_path(kind: &str) -> PathBuf {
    dir().join(format!("{}-{}-{kind}.json", fdl_core::time::now(), pid()))
}

fn base_fields(kind: &str, with_day: bool) -> serde_json::Map<String, Value> {
    let v = json!({
        "v": 1, "rid": uuid::Uuid::new_v4().to_string(), "kind": kind, "version": version(), "commit": option_env!("OH_MY_NOTES_COMMIT").or(option_env!("OH_MY_NOTE_COMMIT")).unwrap_or(""),
        "os": std::env::consts::OS, "os_major": os_major(), "arch": std::env::consts::ARCH, "pid": pid(),
    });
    let mut map = v.as_object().cloned().unwrap_or_default();
    if with_day { map.insert("day".into(), json!(day(fdl_core::time::now()))); }
    map
}

fn base(kind: &str) -> serde_json::Map<String, Value> { base_fields(kind, true) }

fn save(path: &std::path::Path, v: &Value) {
    if let Some(d) = path.parent() { let _ = std::fs::create_dir_all(d); }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap_or_default()).is_ok() { let _ = std::fs::rename(&tmp, path); }
}

fn panicked(info: &std::panic::PanicHookInfo) {
    let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
    let mut r = base("panic");
    r.insert("code".into(), json!("panic"));
    r.insert("thread".into(), json!(thread_name()));
    r.insert("message".into(), json!(scrub(&msg)));
    r.insert("location".into(), json!(info.location().map(|l| location(l.file(), l.line(), l.column())).unwrap_or_default()));
    r.insert("frames".into(), json!(frames().into_iter().map(|(m, o)| json!([m, o])).collect::<Vec<_>>()));
    r.insert("crumbs".into(), json!(crumbs()));
    save(&new_path("panic"), &Value::Object(r));
}

pub fn install() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| { panicked(info); before(info) }));
    crumb("launch", "");
    #[cfg(windows)]
    win::install(&base_fields("exception", false), &dir(), pid());
}

#[cfg(any(windows, test))]
fn head(base: &serde_json::Map<String, Value>) -> Vec<u8> {
    let s = Value::Object(base.clone()).to_string();
    let mut b = s.as_bytes()[..s.len() - 1].to_vec();
    b.push(b',');
    b
}

#[cfg(any(windows, test))]
struct Out { buf: [u8; 8192], n: usize }
#[cfg(any(windows, test))]
impl Out {
    fn put(&mut self, b: &[u8]) { let k = b.len().min(self.buf.len() - self.n); self.buf[self.n..self.n + k].copy_from_slice(&b[..k]); self.n += k; }
    fn num(&mut self, mut v: u64) { let mut d = [0u8; 20]; let mut i = d.len(); loop { i -= 1; d[i] = b'0' + (v % 10) as u8; v /= 10; if v == 0 { break } } self.put(&d[i..]); }
    fn put_day(&mut self, secs: u64) { let d = day_bytes(secs); self.put(b"\"day\":\""); self.put(&d); self.put(b"\","); }
    fn name(&mut self, s: &[u8]) { self.put(b"\""); for &c in s.iter().take(64) { if c.is_ascii_alphanumeric() || b"._+-".contains(&c) { self.put(&[c]) } } self.put(b"\""); }
    fn crumbs_end(&mut self) {
        self.put(b"\"crumbs\":[");
        let n = NEXT.load(Ordering::Acquire);
        let mut first = true;
        for i in n.saturating_sub(CRUMBS)..n {
            let p = RING[i % CRUMBS].load(Ordering::Acquire);
            if p.is_null() { continue }
            let (a, b) = unsafe { *p };
            if !first { self.put(b",") }
            first = false;
            self.put(b"\""); self.put(a.as_bytes()); if !b.is_empty() { self.put(b"."); self.put(b.as_bytes()); } self.put(b"\"");
        }
        self.put(b"]}\n");
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::AtomicBool;
    use std::sync::OnceLock;

    #[repr(C)] struct ExceptionRecord { code: u32, flags: u32, next: *mut ExceptionRecord, address: *mut c_void }
    #[repr(C)] struct Pointers { record: *mut ExceptionRecord, context: *mut c_void }
    #[repr(C)] struct FileTime { low: u32, high: u32 }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetUnhandledExceptionFilter(f: Option<unsafe extern "system" fn(*const Pointers) -> i32>) -> Option<unsafe extern "system" fn(*const Pointers) -> i32>;
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, buf: *mut u16, len: u32) -> u32;
        fn RtlCaptureStackBackTrace(skip: u32, n: u32, buf: *mut *mut c_void, hash: *mut u32) -> u16;
        fn GetSystemTimeAsFileTime(ft: *mut FileTime);
        fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *const c_void, disp: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn WriteFile(handle: *mut c_void, buf: *const c_void, len: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    struct Ready { dir_prefix: Vec<u16>, suffix: Vec<u16>, head: Vec<u8> }
    static READY: OnceLock<Ready> = OnceLock::new();
    static HANDLING: AtomicBool = AtomicBool::new(false);

    pub(super) unsafe fn module_of(ip: *mut c_void, out: &mut [u8; 64]) -> (usize, usize) {
        let mut m = std::ptr::null_mut();
        if unsafe { GetModuleHandleExW(0x4 | 0x2, ip, &mut m) } == 0 { return (0, 0) }
        let mut w = [0u16; 260];
        let n = unsafe { GetModuleFileNameW(m, w.as_mut_ptr(), w.len() as u32) } as usize;
        let start = w[..n].iter().rposition(|&c| c == b'\\' as u16 || c == b'/' as u16).map_or(0, |i| i + 1);
        let mut k = 0;
        for &c in &w[start..n] { if k < out.len() && c < 128 { out[k] = c as u8; k += 1; } }
        (k, m as usize)
    }

    pub(super) fn install(base: &serde_json::Map<String, Value>, crash_dir: &std::path::Path, proc_id: u32) {
        let _ = std::fs::create_dir_all(crash_dir);
        let mut dir_prefix: Vec<u16> = crash_dir.as_os_str().encode_wide().collect();
        if !matches!(dir_prefix.last().copied(), Some(c) if c == b'\\' as u16 || c == b'/' as u16) { dir_prefix.push(b'\\' as u16); }
        let suffix: Vec<u16> = format!("-{proc_id}-exception.json").encode_utf16().chain(Some(0)).collect();
        if READY.set(Ready { dir_prefix, suffix, head: head(base) }).is_err() { return }
        unsafe { SetUnhandledExceptionFilter(Some(filter)); }
    }

    fn format_path_w(buf: &mut [u16; 520], prefix: &[u16], secs: u64, suffix: &[u16]) -> Option<*const u16> {
        let mut digits = [0u16; 20];
        let mut i = digits.len();
        let mut v = secs;
        loop { i -= 1; digits[i] = b'0' as u16 + (v % 10) as u16; v /= 10; if v == 0 { break } }
        let ts = &digits[i..];
        let total = prefix.len() + ts.len() + suffix.len();
        if total > buf.len() || suffix.last() != Some(&0) { return None }
        buf[..prefix.len()].copy_from_slice(prefix);
        buf[prefix.len()..prefix.len() + ts.len()].copy_from_slice(ts);
        buf[prefix.len() + ts.len()..total].copy_from_slice(suffix);
        Some(buf.as_ptr())
    }

    unsafe extern "system" fn filter(p: *const Pointers) -> i32 {
        if HANDLING.swap(true, Ordering::SeqCst) { return 0 }
        let Some(r) = READY.get() else { return 0 };
        let mut ft = FileTime { low: 0, high: 0 };
        unsafe { GetSystemTimeAsFileTime(&mut ft); }
        let secs = filetime_to_unix_secs(ft.low, ft.high);
        let mut o = Out { buf: [0; 8192], n: 0 };
        o.put(&r.head);
        o.put_day(secs);
        let (code, at) = unsafe { if p.is_null() || (*p).record.is_null() { (0, std::ptr::null_mut()) } else { ((*(*p).record).code, (*(*p).record).address) } };
        o.put(b"\"code\":\"0x");
        for i in (0..8).rev() { o.put(&[b"0123456789ABCDEF"[((code >> (i * 4)) & 0xf) as usize]]) }
        o.put(b"\",\"frames\":[");
        let mut ips = [std::ptr::null_mut::<c_void>(); 64];
        ips[0] = at;
        let n = 1 + unsafe { RtlCaptureStackBackTrace(0, 63, ips[1..].as_mut_ptr(), std::ptr::null_mut()) } as usize;
        for (k, &ip) in ips[..n].iter().enumerate() {
            if k > 0 { o.put(b",") }
            let mut name = [0u8; 64];
            let (len, base) = unsafe { module_of(ip, &mut name) };
            o.put(b"["); o.name(if len > 0 { &name[..len] } else { b"?" }); o.put(b","); o.num((ip as u64).wrapping_sub(base as u64)); o.put(b"]");
        }
        o.put(b"],");
        o.crumbs_end();
        let mut path_buf = [0u16; 520];
        if let Some(path) = format_path_w(&mut path_buf, &r.dir_prefix, secs, &r.suffix) {
            const GENERIC_WRITE: u32 = 0x4000_0000;
            const CREATE_ALWAYS: u32 = 2;
            const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
            const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
            unsafe {
                let h = CreateFileW(path, GENERIC_WRITE, 0, std::ptr::null(), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut());
                if !h.is_null() && h != INVALID_HANDLE_VALUE {
                    let mut written = 0u32;
                    WriteFile(h, o.buf.as_ptr().cast(), o.n as u32, &mut written, std::ptr::null_mut());
                    CloseHandle(h);
                }
            }
        }
        0
    }
}

pub fn init(cx: &mut gpui::App) {
    #[cfg(feature = "devtools")]
    test_crash(cx);
    let _ = cx;
}

#[cfg(feature = "devtools")]
fn test_crash(cx: &mut gpui::App) {
    let Some(what) = fdl_core::app_dirs::env_var("OH_MY_NOTES_CRASH_TEST", "OH_MY_NOTE_CRASH_TEST") else { return };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
        cx.update(|_| {
            crumb("test", "crash");
            match what.as_str() {
                "thread" => { let _ = std::thread::Builder::new().name("crash-test".into()).spawn(|| panic!("crash test on a thread, file /Users/someone/私人笔记.md")).map(|h| h.join()); }
                "abort" => std::process::abort(),
                "segv" => unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u64>(), 1) },
                _ => panic!("crash test: index 123456 out of range in \"我的日记\" at /Users/someone/Notes/a.md"),
            }
        });
    }).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubbing_takes_out_what_could_be_the_users() {
        let s = scrub("called `Result::unwrap()` on an `Err` value: Os { code: 2, message: \"No such file\" } at /Users/me/Notes/日记.md line 123456");
        assert!(!s.contains("Users") && !s.contains("日记") && !s.contains("No such") && !s.contains("123456"), "{s}");
        assert!(s.contains("called") && s.contains("code: 2"), "{s}");
        assert_eq!(scrub("index out of bounds: the len is 3 but the index is 7"), "index out of bounds: the len is 3 but the index is 7");
        assert_eq!(location("/Users/me/oh-my-notes/src/board/mod.rs", 12, 5), "src/board/mod.rs:12:5");
        assert_eq!(location("C:\\b\\omn\\src\\app.rs", 1, 2), "src/app.rs:1:2");
    }

    #[test]
    fn crumbs_keep_the_last_forty_in_order() {
        for _ in 0..50 { crumb("open", "doc"); }
        crumb("open", "board");
        crumb("board.tool", "rectangle");
        let c = crumbs();
        assert_eq!(c.len(), CRUMBS);
        assert_eq!(c[CRUMBS - 2..], ["open.board".to_string(), "board.tool.rectangle".to_string()]);
    }

    #[test]
    fn dynamic_crash_day_and_zero_alloc_json_output_stay_valid() {
        assert_eq!(day_bytes(0), *b"1970-01-01");
        assert_eq!(day_bytes(1_709_164_800), *b"2024-02-29");
        assert_eq!(day_bytes(1_767_225_600), *b"2026-01-01");
        assert_eq!(day(1_767_225_600), "2026-01-01");

        let epoch_ft: u64 = 116_444_736_000_000_000;
        assert_eq!(filetime_to_unix_secs(epoch_ft as u32, (epoch_ft >> 32) as u32), 0);
        let y2026_ft: u64 = (11_644_473_600 + 1_767_225_600) * 10_000_000;
        assert_eq!(filetime_to_unix_secs(y2026_ft as u32, (y2026_ft >> 32) as u32), 1_767_225_600);

        let prefix = head(&base_fields("signal", false));
        let mut o = Out { buf: [0; 8192], n: 0 };
        o.put(&prefix);
        o.put_day(1_767_225_600);
        o.put(b"\"code\":\"SIGSEGV\",\"frames\":[[");
        o.name(b"oh_my_notes");
        o.put(b",");
        o.num(42);
        o.put(b"]],");
        o.crumbs_end();
        let parsed: Value = serde_json::from_slice(&o.buf[..o.n]).expect("valid crash json");
        assert_eq!(parsed["day"], "2026-01-01");
        assert_eq!(parsed["code"], "SIGSEGV");
        assert_eq!(parsed["frames"], json!([["oh_my_notes", 42]]));
        assert!(parsed["crumbs"].is_array());
    }
}
