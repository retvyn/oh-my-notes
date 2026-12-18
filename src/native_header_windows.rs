use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

pub fn has_liquid_glass() -> bool { false }

pub fn sync_dark_mode(hwnd: HWND, dark: bool) {
    let flag = windows::core::BOOL(i32::from(dark));
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const flag).cast(),
            std::mem::size_of::<windows::core::BOOL>() as u32,
        );
    }
}

#[derive(Default)]
pub struct NativeSidebar { dark: Cell<Option<bool>> }
impl NativeSidebar {
    pub fn sync_glass(&self, _: f32, dark: bool, _: Option<u32>, _: f32, _: bool, window: &Window) {
        if self.dark.get() == Some(dark) { return; }
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return; };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return; };
        let hwnd = HWND(handle.hwnd.get() as *mut std::ffi::c_void);
        sync_dark_mode(hwnd, dark);
        self.dark.set(Some(dark));
    }
}
