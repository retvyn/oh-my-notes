#[cfg(feature = "hotpatch")]
static PATCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn start() {
    #[cfg(feature = "hotpatch")]
    {
        dioxus_devtools::connect_subsecond();
        subsecond::register_handler(std::sync::Arc::new(|| { PATCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }));
    }
}

pub fn watch(_cx: &mut gpui::App) {
    #[cfg(feature = "hotpatch")]
    _cx.spawn(async move |cx| {
        let mut seen = 0;
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            let now = PATCHES.load(std::sync::atomic::Ordering::Relaxed);
            if now != seen { seen = now; cx.update(|cx| cx.refresh_windows()); }
        }
    }).detach();
}

#[inline(always)]
pub fn call<R>(f: impl FnMut() -> R) -> R {
    #[cfg(feature = "hotpatch")]
    { subsecond::call(f) }
    #[cfg(not(feature = "hotpatch"))]
    { let mut f = f; f() }
}
