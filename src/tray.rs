#![cfg_attr(not(windows), allow(dead_code))]

use gpui::App;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd { Open, NewDoc, Update, Quit }

static SHOWN: AtomicBool = AtomicBool::new(false);
static UPDATE: AtomicBool = AtomicBool::new(false);
static PICKED: std::sync::Mutex<(Vec<Cmd>, Option<std::task::Waker>)> = std::sync::Mutex::new((Vec::new(), None));

pub const SUPPORTED: bool = cfg!(windows);

pub fn keeps_running() -> bool { SHOWN.load(Ordering::Acquire) && crate::settings::prefs().close_to_tray }

fn send(cmd: Cmd) {
    let Ok(mut p) = PICKED.lock() else { return };
    p.0.push(cmd);
    if let Some(w) = p.1.take() { w.wake() }
}

fn picked() -> impl std::future::Future<Output = Vec<Cmd>> {
    std::future::poll_fn(|cx| {
        let Ok(mut p) = PICKED.lock() else { return std::task::Poll::Pending };
        if p.0.is_empty() { p.1 = Some(cx.waker().clone()); std::task::Poll::Pending } else { std::task::Poll::Ready(std::mem::take(&mut p.0)) }
    })
}

pub fn init(cx: &mut App) {
    if !SUPPORTED || crate::devtools::scripted() { return }
    cx.spawn(async |cx| loop {
        for cmd in picked().await { cx.update(|cx| handle(cmd, cx)); }
    }).detach();
    cx.on_app_quit(|_| { take_down(); async {} }).detach();
    sync();
}

pub fn sync() {
    if !SUPPORTED || crate::devtools::scripted() { return }
    let want = crate::settings::prefs().close_to_tray;
    if want && !SHOWN.load(Ordering::Acquire) {
        let up = imp::add();
        crate::logging::write(if up { "tray: icon up" } else { "tray: no system tray; closing the last window quits" });
        SHOWN.store(up, Ordering::Release);
    } else if !want { take_down() }
}

fn take_down() {
    if SHOWN.swap(false, Ordering::AcqRel) { imp::remove() }
}

pub fn update_ready(ready: bool) {
    if UPDATE.swap(ready, Ordering::AcqRel) != ready && SHOWN.load(Ordering::Acquire) { imp::refresh() }
}

pub fn left_running(cx: &mut App) {
    let mut p = crate::settings::prefs();
    if p.tray_hinted { return }
    p.tray_hinted = true;
    if let Err(e) = crate::settings::save(&p) { crate::logging::write(&format!("tray: {e}")) }
    use crate::settings::tr;
    notify(tr("Oh My Notes 仍在后台运行", "Oh My Notes is still running"), tr("可在系统托盘中找到。", "You can find it in the system tray."), cx);
}

pub fn notify(title: &str, body: &str, cx: &mut App) {
    if SHOWN.load(Ordering::Acquire) && imp::notice(title, body) { return }
    cx.show_system_notification(gpui::SystemNotification { tag: "omn-tray".into(), title: title.to_string().into(), body: body.to_string().into(), actions: vec![] });
}

fn handle(cmd: Cmd, cx: &mut App) {
    match cmd {
        Cmd::Open => crate::local_files::show_app(cx),
        Cmd::NewDoc => {
            crate::local_files::show_app(cx);
            cx.spawn(async |cx| {
                for _ in 0..200 {
                    let done = cx.update(|cx| {
                        let Some(w) = crate::local_files::front_window(cx) else { return true };
                        w.update(cx, |ws, window, cx| { if ws.starting() { return false } ws.new_doc(window, cx); true }).unwrap_or(true)
                    });
                    if done { return }
                    cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                }
            }).detach();
        }
        Cmd::Update => crate::update::install(cx),
        Cmd::Quit => crate::app::quit(cx),
    }
}

fn items() -> Vec<(Cmd, &'static str)> {
    use crate::settings::tr;
    let mut v = vec![(Cmd::Open, tr("打开 Oh My Notes", "Open Oh My Notes")), (Cmd::NewDoc, tr("新建文档", "New Document"))];
    if UPDATE.load(Ordering::Acquire) { v.push((Cmd::Update, tr("重启以更新", "Restart to Update"))) }
    v.push((Cmd::Quit, tr("退出 Oh My Notes", "Quit Oh My Notes")));
    v
}

#[cfg(windows)]
mod imp {
    use super::{Cmd, items, send};
    use std::cell::Cell;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Controls::{LIM_LARGE, LIM_SMALL, LoadIconMetric};
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    const WM_TRAY: u32 = WM_APP + 0x51;
    const SELECT: u32 = WM_USER;
    const KEYSELECT: u32 = WM_USER + 1;
    const ID: u32 = 1;
    thread_local! {
        static WINDOW: Cell<isize> = const { Cell::new(0) };
        static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    }

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    fn fill(to: &mut [u16], s: &str) { let n = to.len() - 1; for (d, c) in to.iter_mut().zip(s.encode_utf16().take(n).chain([0])) { *d = c } }
    fn instance() -> HINSTANCE { unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() } }
    fn icon(size: windows::Win32::UI::Controls::_LI_METRIC) -> HICON { unsafe { LoadIconMetric(Some(instance()), PCWSTR(1 as _), size).unwrap_or_default() } }
    fn data(hwnd: HWND) -> NOTIFYICONDATAW { NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ID, ..Default::default() } }

    pub fn add() -> bool {
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance(), lpszClassName: w!("OhMyNotesTray"), ..Default::default() };
            RegisterClassW(&class);
            TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let hwnd = match CreateWindowExW(WS_EX_TOOLWINDOW, w!("OhMyNotesTray"), w!("Oh My Notes"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(instance()), None) {
                Ok(h) => h,
                Err(e) => { crate::logging::write(&format!("tray: window: {e}")); return false }
            };
            WINDOW.set(hwnd.0 as isize);
            if put(hwnd) { return true }
            let _ = DestroyWindow(hwnd);
            WINDOW.set(0);
            false
        }
    }

    fn put(hwnd: HWND) -> bool {
        let mut d = data(hwnd);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = icon(LIM_SMALL);
        fill(&mut d.szTip, "Oh My Notes");
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() { crate::logging::write(&format!("tray: NIM_ADD: {}", windows::core::Error::from_win32())); return false }
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
        true
    }

    pub fn remove() {
        let hwnd = HWND(WINDOW.replace(0) as _);
        if hwnd.0.is_null() { return }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
            let _ = DestroyWindow(hwnd);
        }
    }

    pub fn refresh() {}

    pub fn notice(title: &str, body: &str) -> bool {
        let hwnd = HWND(WINDOW.get() as _);
        if hwnd.0.is_null() { return false }
        let mut d = data(hwnd);
        d.uFlags = NIF_INFO;
        fill(&mut d.szInfoTitle, title);
        fill(&mut d.szInfo, body);
        d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        d.hBalloonIcon = icon(LIM_LARGE);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() }
    }

    fn menu(hwnd: HWND, x: i32, y: i32) {
        let items = items();
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let labels: Vec<Vec<u16>> = items.iter().map(|(_, l)| wide(l)).collect();
            for (i, ((cmd, _), label)) in items.iter().zip(&labels).enumerate() {
                if *cmd == Cmd::Quit { let _ = AppendMenuW(m, MF_SEPARATOR, 0, None); }
                let _ = AppendMenuW(m, MF_STRING, i + 1, PCWSTR(label.as_ptr()));
            }
            let _ = SetMenuDefaultItem(m, 1, 0);
            let _ = SetForegroundWindow(hwnd);
            let picked = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0, x, y, hwnd, None).0;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            if let Some((cmd, _)) = (picked as usize).checked_sub(1).and_then(|i| items.get(i)) { send(*cmd) }
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_TRAY {
            match (lparam.0 & 0xffff) as u32 {
                SELECT | KEYSELECT | WM_LBUTTONDBLCLK => send(Cmd::Open),
                WM_CONTEXTMENU => menu(hwnd, (wparam.0 & 0xffff) as i16 as i32, ((wparam.0 >> 16) & 0xffff) as i16 as i32),
                _ => {}
            }
            return LRESULT(0)
        }
        if msg != 0 && msg == TASKBAR_CREATED.get() { put(hwnd); return LRESULT(0) }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn add() -> bool { false }
    pub fn remove() {}
    pub fn refresh() {}
    pub fn notice(_title: &str, _body: &str) -> bool { false }
}
