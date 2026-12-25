#[cfg(windows)]
pub const SHOW: &str = "ohmynotes:show";
#[cfg(windows)]
pub const HERE: &str = "ohmynotes:here";

#[cfg(any(windows, test))]
const MAX_PAYLOAD_BYTES: usize = 1 << 20;
#[cfg(any(windows, test))]
const DEDUP_WINDOW: std::time::Duration = std::time::Duration::from_millis(750);
#[cfg(windows)]
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(any(windows, test))]
struct ReceivedQueue {
    items: Vec<String>,
    last: Option<(Vec<String>, std::time::Instant)>,
}

#[cfg(any(windows, test))]
impl ReceivedQueue {
    const fn new() -> Self {
        Self { items: Vec::new(), last: None }
    }

    fn push_at(&mut self, args: Vec<String>, now: std::time::Instant) -> bool {
        if args.is_empty() {
            return false;
        }
        if let Some((prev, at)) = &self.last
            && *prev == args
            && now.saturating_duration_since(*at) < DEDUP_WINDOW
        {
            return false;
        }
        self.last = Some((args.clone(), now));
        self.items.extend(args);
        true
    }

    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.items)
    }
}

#[cfg(windows)]
static RECEIVED: std::sync::Mutex<ReceivedQueue> = std::sync::Mutex::new(ReceivedQueue::new());

fn encode(args: &[String]) -> Vec<u8> { args.iter().flat_map(|a| a.bytes().chain([0])).collect() }

fn decode(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).filter(|a| !a.is_empty()).filter_map(|a| String::from_utf8(a.to_vec()).ok()).collect()
}

fn key(user: &str, program: &str, home: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{user}\0{program}\0{home}"));
    format!("oh-my-notes-{}", digest[..8].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[cfg(windows)]
fn own_key() -> String {
    let program = std::env::current_exe().ok().unwrap_or_default().to_string_lossy().to_lowercase();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let home = fdl_core::app_dirs::home_env().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    key(&user, &program, &home)
}

#[cfg(windows)]
pub fn hand_over(args: &[String]) -> bool {
    !args.is_empty() && send(&encode(args)).inspect_err(|e| crate::logging::write(&format!("no running copy took the files: {e}"))).is_ok()
}

#[cfg(windows)]
pub fn listen() { let _ = std::thread::Builder::new().name("single-instance".into()).spawn(serve); }

#[cfg(any(windows, test))]
fn decode_bounded(bytes: &[u8]) -> Option<Vec<String>> {
    (bytes.len() <= MAX_PAYLOAD_BYTES).then(|| decode(bytes))
}

#[cfg(windows)]
pub fn take() -> Vec<String> { RECEIVED.lock().map(|mut r| r.take()).unwrap_or_default() }

#[cfg(windows)]
fn read_pipe_bounded(handle: windows::Win32::Foundation::HANDLE) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::windows::io::FromRawHandle;
    let mut file = unsafe { std::fs::File::from_raw_handle(handle.0 as _) };
    let deadline = std::time::Instant::now() + READ_TIMEOUT;
    let mut bytes = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut avail = 0u32;
        match unsafe { windows::Win32::System::Pipes::PeekNamedPipe(handle, None, 0, None, Some(std::ptr::from_mut(&mut avail)), None) } {
            Ok(()) if avail > 0 => {
                let room = MAX_PAYLOAD_BYTES.saturating_sub(bytes.len());
                if room == 0 {
                    return None;
                }
                let want = (avail as usize).min(buf.len()).min(room);
                match file.read(&mut buf[..want]) {
                    Ok(0) => break,
                    Ok(n) => bytes.extend_from_slice(&buf[..n]),
                    Err(_) => break,
                }
            }
            Ok(()) => {
                if std::time::Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
    Some(bytes)
}

#[cfg(windows)]
fn receive_handle(handle: windows::Win32::Foundation::HANDLE) {
    let Some(bytes) = read_pipe_bounded(handle) else { return };
    let Some(args) = decode_bounded(&bytes) else { return };
    let pushed = RECEIVED.lock().map(|mut r| r.push_at(args, std::time::Instant::now())).unwrap_or(false);
    if pushed {
        crate::local_files::arrived();
    }
}

#[cfg(windows)]
fn pipe() -> String { format!(r"\\.\pipe\{}", own_key()) }

#[cfg(windows)]
fn send(bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::windows::io::AsRawHandle;
    let name = pipe();
    let mut tries = 0;
    let mut f = loop {
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Err(e) if e.raw_os_error() == Some(231) && tries < 20 => { tries += 1; std::thread::sleep(std::time::Duration::from_millis(50)); }
            r => break r?,
        }
    };
    unsafe {
        let mut pid = 0u32;
        if windows::Win32::System::Pipes::GetNamedPipeServerProcessId(windows::Win32::Foundation::HANDLE(f.as_raw_handle() as _), &mut pid).is_ok() {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
        }
    }
    f.write_all(bytes)
}

#[cfg(windows)]
fn serve() {
    use windows::Win32::{Foundation::ERROR_PIPE_CONNECTED, Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND}, System::Pipes::*};
    let name: Vec<u16> = pipe().encode_utf16().chain([0]).collect();
    let create = |first: bool| unsafe {
        let flags = if first { PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE } else { PIPE_ACCESS_INBOUND };
        let h = CreateNamedPipeW(windows::core::PCWSTR(name.as_ptr()), flags, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 0, 64 * 1024, 0, None);
        (!h.is_invalid()).then_some(h)
    };
    let Some(mut next) = create(true) else { return };
    loop {
        let connected = unsafe { ConnectNamedPipe(next, None) };
        if connected.is_err_and(|e| e.code() != windows::core::HRESULT::from_win32(ERROR_PIPE_CONNECTED.0)) {
            unsafe { let _ = windows::Win32::Foundation::CloseHandle(next); }
            match create(false) { Some(h) => { next = h; continue } None => return }
        }
        let current = next;
        let Some(h) = create(false) else { receive_handle(current); return };
        next = h;
        receive_handle(current);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn handoff_round_trips() {
        let args: Vec<String> = [r"C:\Users\韩梅梅\笔记\会议 记录.md", "/home/u/Notes/naïve 📝.md", "ohmynotes://open?path=a%20b"].map(String::from).into();
        assert_eq!(super::decode(&super::encode(&args)), args);
        assert!(super::decode(&super::encode(&[])).is_empty());
        assert_eq!(super::decode(b"/a.md\0\xff\xfe\0/b.md\0"), ["/a.md", "/b.md"]);
    }

    #[test]
    fn one_name_per_user_program_and_library() {
        let k = super::key("u", "/opt/Oh My Notes.AppImage", "");
        assert_eq!(k, super::key("u", "/opt/Oh My Notes.AppImage", ""));
        assert!(k.starts_with("oh-my-notes-") && k.len() == 28 && k.is_ascii());
        assert_ne!(k, super::key("v", "/opt/Oh My Notes.AppImage", ""));
        assert_ne!(k, super::key("u", "/opt/Other.AppImage", ""));
        assert_ne!(k, super::key("u", "/opt/Oh My Notes.AppImage", "/tmp/lib"));
    }

    #[test]
    fn received_queue_deduplicates_within_750ms_and_enforces_size_cap() {
        let mut q = super::ReceivedQueue::new();
        let t0 = std::time::Instant::now();
        let a = vec!["ohmynotes://open?doc=1".to_string()];
        let b = vec!["ohmynotes://open?doc=2".to_string()];
        assert!(q.push_at(a.clone(), t0));
        assert!(!q.push_at(a.clone(), t0 + std::time::Duration::from_millis(749)));
        assert!(q.push_at(b.clone(), t0 + std::time::Duration::from_millis(100)));
        assert!(q.push_at(a.clone(), t0 + std::time::Duration::from_millis(200)));
        assert_eq!(q.take(), vec![a[0].clone(), b[0].clone(), a[0].clone()]);
        assert!(!q.push_at(a.clone(), t0 + std::time::Duration::from_millis(900)));
        assert!(q.push_at(a.clone(), t0 + std::time::Duration::from_millis(950)));
        assert_eq!(q.take(), a);
        assert!(super::decode_bounded(&vec![b'a'; super::MAX_PAYLOAD_BYTES + 1]).is_none());
        assert!(super::decode_bounded(b"/a.md\0").is_some());
    }
}
