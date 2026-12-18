#[cfg(windows)]
pub const SHOW: &str = "ohmynotes:show";
#[cfg(windows)]
pub const HERE: &str = "ohmynotes:here";

#[cfg(windows)]
static RECEIVED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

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

#[cfg(windows)]
pub fn take() -> Vec<String> { RECEIVED.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default() }

#[cfg(windows)]
fn receive(mut from: impl std::io::Read) {
    use std::io::Read;
    let mut bytes = Vec::new();
    if from.by_ref().take(1 << 20).read_to_end(&mut bytes).is_ok() && let Ok(mut r) = RECEIVED.lock() { r.extend(decode(&bytes)); }
    crate::local_files::arrived();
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
    use std::os::windows::io::FromRawHandle;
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
        let Some(h) = create(false) else { receive(unsafe { std::fs::File::from_raw_handle(current.0 as _) }); return };
        next = h;
        receive(unsafe { std::fs::File::from_raw_handle(current.0 as _) });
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
}
