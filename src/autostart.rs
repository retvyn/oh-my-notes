pub const BACKGROUND: &str = "--background";

pub fn supported() -> bool { imp::supported() }

static ON: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

pub fn refresh() {
    ON.store(2, std::sync::atomic::Ordering::Relaxed);
}

pub fn enabled() -> bool {
    use std::sync::atomic::Ordering;
    match ON.load(Ordering::Relaxed) { 2 => { let on = imp::enabled(); ON.store(on as u8, Ordering::Relaxed); on } v => v == 1 }
}

pub fn set(on: bool) -> Result<(), String> {
    let r = imp::set(on);
    ON.store(2, std::sync::atomic::Ordering::Relaxed);
    r
}

pub fn at_login() -> bool {
    static AT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AT.get_or_init(|| std::env::args().skip(1).any(|a| a == BACKGROUND) || imp::launched_as_login_item())
}

#[cfg(target_os = "macos")]
mod imp {
    use objc::runtime::{BOOL, Class, NO, Object};
    use objc::{msg_send, sel, sel_impl};

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    fn service() -> Option<*mut Object> {
        let class = Class::get("SMAppService")?;
        let s: *mut Object = unsafe { msg_send![class, mainAppService] };
        (!s.is_null()).then_some(s)
    }

    pub fn supported() -> bool { service().is_some() }

    pub fn enabled() -> bool { service().is_some_and(|s| { let st: isize = unsafe { msg_send![s, status] }; matches!(st, 1 | 2) }) }

    pub fn set(on: bool) -> Result<(), String> {
        let s = service().ok_or("SMAppService")?;
        let mut err: *mut Object = std::ptr::null_mut();
        let ok: BOOL = unsafe { if on { msg_send![s, registerAndReturnError: &mut err] } else { msg_send![s, unregisterAndReturnError: &mut err] } };
        if ok != NO || err.is_null() { return Ok(()) }
        let desc: *mut Object = unsafe { msg_send![err, localizedDescription] };
        let utf8: *const std::ffi::c_char = unsafe { msg_send![desc, UTF8String] };
        Err(if utf8.is_null() { "SMAppService".into() } else { unsafe { std::ffi::CStr::from_ptr(utf8) }.to_string_lossy().into_owned() })
    }

    pub fn launched_as_login_item() -> bool {
        const OPEN_APPLICATION: u32 = u32::from_be_bytes(*b"oapp");
        const PROP_DATA: u32 = u32::from_be_bytes(*b"prdt");
        const LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");
        let Some(class) = Class::get("NSAppleEventManager") else { return false };
        unsafe {
            let m: *mut Object = msg_send![class, sharedAppleEventManager];
            let ev: *mut Object = msg_send![m, currentAppleEvent];
            if ev.is_null() { return false }
            let id: u32 = msg_send![ev, eventID];
            if id != OPEN_APPLICATION { return false }
            let p: *mut Object = msg_send![ev, paramDescriptorForKeyword: PROP_DATA];
            if p.is_null() { return false }
            let code: u32 = msg_send![p, enumCodeValue];
            code == LOGIN_ITEM
        }
    }
}

#[cfg(windows)]
mod imp {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Oh My Notes";
    const LEGACY_NAME: &str = "Oh My Note";

    fn command() -> Option<String> { Some(format!("\"{}\" {}", std::env::current_exe().ok()?.display(), super::BACKGROUND)) }

    pub fn supported() -> bool { true }

    pub fn enabled() -> bool {
        let Some(cmd) = command() else { return false };
        let Ok(key) = windows_registry::CURRENT_USER.open(RUN) else { return false };
        [NAME, LEGACY_NAME].into_iter().any(|n| key.get_string(n).ok().is_some_and(|v| v.eq_ignore_ascii_case(&cmd)))
    }

    pub fn set(on: bool) -> Result<(), String> {
        let key = windows_registry::CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
        if on {
            let _ = key.remove_value(LEGACY_NAME);
            key.set_string(NAME, command().ok_or("current_exe")?).map_err(|e| e.to_string())
        } else {
            let _ = key.remove_value(LEGACY_NAME);
            match key.remove_value(NAME) { Ok(()) => Ok(()), Err(_) if key.get_string(NAME).is_err() => Ok(()), Err(e) => Err(e.to_string()) }
        }
    }

    pub fn launched_as_login_item() -> bool { false }
}
