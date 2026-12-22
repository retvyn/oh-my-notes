use gpui::*;
use std::path::PathBuf;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::time::Duration;

pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

#[cfg(any(test, target_os = "macos"))]
mod pdf_links;

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
static EXPORT_IN_FLIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
fn unique_temp_path(label: &str, ext: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    fdl_core::vfs::temp_dir().join(format!("oh-my-notes-print-{}-{seq}-{label}.{ext}", fdl_core::vfs::process_id()))
}

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
struct ExportGuard;

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
impl ExportGuard {
    fn acquire() -> Option<Self> {
        (!EXPORT_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel)).then_some(Self)
    }
}

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
impl Drop for ExportGuard {
    fn drop(&mut self) {
        EXPORT_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
struct TempFiles(Vec<PathBuf>);

#[cfg(any(test, target_os = "macos", target_os = "windows"))]
impl Drop for TempFiles {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(any(test, target_os = "macos"))]
struct DeferredOp<R> {
    done: std::sync::atomic::AtomicU8,
    deferred: std::sync::Mutex<Option<R>>,
}

#[cfg(any(test, target_os = "macos"))]
impl<R> DeferredOp<R> {
    fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            done: std::sync::atomic::AtomicU8::new(0),
            deferred: std::sync::Mutex::new(None),
        })
    }

    fn finish(&self, ok: bool) -> Option<R> {
        let mut slot = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
        self.done.store(if ok { 1 } else { 2 }, std::sync::atomic::Ordering::Release);
        slot.take()
    }

    fn state(&self) -> u8 {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }

    fn abandon(&self, resources: R) -> Option<R> {
        let mut slot = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
        if self.done.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return Some(resources);
        }
        *slot = Some(resources);
        None
    }
}

#[cfg(any(test, target_os = "macos"))]
struct OpLease<R> {
    op: std::sync::Arc<DeferredOp<R>>,
    resources: Option<R>,
}

#[cfg(any(test, target_os = "macos"))]
impl<R> OpLease<R> {
    fn new(op: std::sync::Arc<DeferredOp<R>>, resources: R) -> Self {
        Self { op, resources: Some(resources) }
    }

    fn take(&mut self) -> Option<R> {
        self.resources.take()
    }
}

#[cfg(any(test, target_os = "macos"))]
impl<R> Drop for OpLease<R> {
    fn drop(&mut self) {
        if let Some(resources) = self.resources.take() {
            drop(self.op.abandon(resources));
        }
    }
}

pub enum Job {
    #[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
    Pdf(PathBuf),
    Print,
}

pub async fn run(html: String, title: String, job: Job, parent: usize, cx: &mut AsyncApp) -> Result<bool, String> {
    let numbers = crate::settings::prefs().page_numbers;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let Some(guard) = ExportGuard::acquire() else {
        return Err(crate::settings::tr("另一个打印或导出任务正在进行中，请稍候", "Another print or export task is already in progress").into());
    };
    #[cfg(target_os = "macos")]
    {
        native::run(html, title, job, numbers, parent, guard, cx).await
    }
    #[cfg(target_os = "windows")]
    {
        let _guard = guard;
        let html = if numbers { html.replacen("</head>", "<style>@page{@bottom-center{content:counter(page);font:9pt sans-serif;color:#737373}}</style></head>", 1) } else { html };
        webview2::run(html, title, job, parent, cx).await
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (html, title, job, numbers, parent, cx);
        Err(crate::settings::tr("打印和导出 PDF 需要 macOS 或 Windows", "Printing and PDF export need macOS or Windows").into())
    }
}

pub fn parent_of(window: &Window) -> usize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok().map(|h| h.as_raw()) {
        Some(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as usize,
        Some(RawWindowHandle::Win32(h)) => h.hwnd.get() as usize,
        _ => 0,
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod native {
    use super::*;
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use objc::declare::ClassDecl;
    use objc::runtime::{BOOL, Class, NO, Object, Sel, YES};
    use objc::{class, msg_send, sel, sel_impl};

    #[link(name = "WebKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        static NSPrintJobSavingURL: *mut Object;
        static NSPrintSaveJob: *mut Object;
    }

    #[link(name = "PDFKit", kind = "framework")]
    unsafe extern "C" {}

    type Cg = *mut std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPDFContextCreateWithURL(url: *mut Object, media_box: *const CGRect, info: *mut Object) -> Cg;
        fn CGPDFContextBeginPage(c: Cg, info: *mut Object);
        fn CGPDFContextEndPage(c: Cg);
        fn CGPDFContextClose(c: Cg);
        fn CGPDFContextSetURLForRect(c: Cg, url: *mut Object, rect: CGRect);
        fn CGContextDrawPDFPage(c: Cg, page: Cg);
        fn CGContextRelease(c: Cg);
    }

    #[cfg(test)]
    pub(super) fn number_pages(src: &std::path::Path, dst: &std::path::Path) -> Option<usize> {
        finish_pdf(src, dst, true, &Default::default())
    }

    fn finish_pdf(src: &std::path::Path, dst: &std::path::Path, numbers: bool, anchors: &pdf_links::Anchors) -> Option<usize> {
        unsafe {
            let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
            let url = |p: &std::path::Path| -> *mut Object { msg_send![class!(NSURL), fileURLWithPath: ns_string(&p.to_string_lossy())] };
            let doc: *mut Object = msg_send![class!(PDFDocument), alloc];
            let doc: *mut Object = msg_send![doc, initWithURL: url(src)];
            let pages: usize = if doc.is_null() { 0 } else { msg_send![doc, pageCount] };
            let missing = pdf_links::missing(doc, pages, anchors);
            if !numbers && pages > 0 {
                let ok = if missing.iter().all(Vec::is_empty) {
                    std::fs::copy(src, dst).is_ok()
                } else {
                    pdf_links::save(doc, &missing, url(dst))
                };
                let _: () = msg_send![doc, release];
                let _: () = msg_send![pool, drain];
                return ok.then_some(pages);
            }
            let c = if pages == 0 { std::ptr::null_mut() } else { CGPDFContextCreateWithURL(url(dst), std::ptr::null(), std::ptr::null_mut()) };
            if !c.is_null() {
                let font: *mut Object = msg_send![class!(NSFont), systemFontOfSize: 9f64];
                let ink: *mut Object = msg_send![class!(NSColor), colorWithCalibratedWhite: 0.45f64 alpha: 1f64];
                let look: *mut Object = msg_send![class!(NSMutableDictionary), dictionary];
                let _: () = msg_send![look, setObject: font forKey: ns_string("NSFont")];
                let _: () = msg_send![look, setObject: ink forKey: ns_string("NSColor")];
                let graphics: *mut Object = msg_send![class!(NSGraphicsContext), graphicsContextWithCGContext: c flipped: NO];
                for (i, add) in missing.iter().enumerate() {
                    let page: *mut Object = msg_send![doc, pageAtIndex: i];
                    let sheet: CGRect = msg_send![page, boundsForBox: 0isize];
                    let data: *mut Object = msg_send![class!(NSData), dataWithBytes: &sheet as *const CGRect length: std::mem::size_of::<CGRect>()];
                    let info: *mut Object = msg_send![class!(NSDictionary), dictionaryWithObject: data forKey: ns_string("MediaBox")];
                    CGPDFContextBeginPage(c, info);
                    let drawn: Cg = msg_send![page, pageRef];
                    CGContextDrawPDFPage(c, drawn);
                    let notes: *mut Object = msg_send![page, annotations];
                    let n: usize = msg_send![notes, count];
                    for k in 0..n {
                        let note: *mut Object = msg_send![notes, objectAtIndex: k];
                        let link = pdf_links::link(note);
                        let at: CGRect = msg_send![note, bounds];
                        if !link.is_null() { CGPDFContextSetURLForRect(c, link, at) }
                    }
                    for &(at, url) in add { CGPDFContextSetURLForRect(c, url, at); }
                    let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
                    let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: graphics];
                    let text = ns_string(&(i + 1).to_string());
                    let size: CGSize = msg_send![text, sizeWithAttributes: look];
                    let at = CGPoint::new(sheet.origin.x + (sheet.size.width - size.width) / 2., sheet.origin.y + (MARGIN_Y - size.height) / 2.);
                    let _: () = msg_send![text, drawAtPoint: at withAttributes: look];
                    let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
                    CGPDFContextEndPage(c);
                }
                CGPDFContextClose(c);
                CGContextRelease(c);
            }
            if !doc.is_null() { let _: () = msg_send![doc, release]; }
            let _: () = msg_send![pool, drain];
            (!c.is_null()).then_some(pages)
        }
    }

    const PAPER: (f64, f64) = (595.28, 841.89);
    const MARGIN_X: f64 = 48.;
    const MARGIN_Y: f64 = 40.;
    const PX_PER_PT: f64 = 96. / 72.;
    const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
    const PDF_TIMEOUT: Duration = Duration::from_secs(120);

    struct ObjcHandle(usize);

    impl Drop for ObjcHandle {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    let _: () = msg_send![self.0 as *mut Object, release];
                }
            }
        }
    }

    struct OffscreenWebView {
        holder: usize,
        web: usize,
    }

    impl OffscreenWebView {
        fn new(width: f64, html: &str) -> Self {
            let (holder, web) = offscreen(width, html, |_| {});
            Self { holder: holder as usize, web: web as usize }
        }

        fn holder(&self) -> *mut Object {
            self.holder as *mut Object
        }

        fn web(&self) -> *mut Object {
            self.web as *mut Object
        }
    }

    impl Drop for OffscreenWebView {
        fn drop(&mut self) {
            if self.holder != 0 || self.web != 0 {
                close(self.holder as *mut Object, self.web as *mut Object);
            }
        }
    }

    struct OpResources {
        _delegate: ObjcHandle,
        _doc: Option<ObjcHandle>,
        _web: Option<OffscreenWebView>,
        guard: Option<ExportGuard>,
    }

    extern "C" fn did_run(_: &Object, _: Sel, _op: *mut Object, success: BOOL, ctx: *mut std::ffi::c_void) {
        if !ctx.is_null() {
            let op = unsafe { std::sync::Arc::from_raw(ctx as *const DeferredOp<OpResources>) };
            drop(op.finish(success == YES));
        }
    }

    fn delegate_class() -> &'static Class {
        if let Some(c) = Class::get("FDLPrintDelegate") {
            return c;
        }
        let mut decl = ClassDecl::new("FDLPrintDelegate", class!(NSObject)).expect("FDLPrintDelegate");
        unsafe {
            decl.add_method(
                sel!(printOperationDidRun:success:contextInfo:),
                did_run as extern "C" fn(&Object, Sel, *mut Object, BOOL, *mut std::ffi::c_void),
            );
        }
        decl.register()
    }

    pub(crate) unsafe fn ns_string(s: &str) -> *mut Object {
        unsafe {
            let o: *mut Object = msg_send![class!(NSString), alloc];
            let o: *mut Object = msg_send![o, initWithBytes: s.as_ptr() length: s.len() encoding: 4usize];
            msg_send![o, autorelease]
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect::new(&CGPoint::new(x, y), &CGSize::new(w, h))
    }

    pub(crate) fn offscreen(width: f64, html: &str, setup: impl FnOnce(*mut Object)) -> (*mut Object, *mut Object) {
        unsafe {
            let holder: *mut Object = msg_send![class!(NSWindow), alloc];
            let holder: *mut Object = msg_send![holder,
                initWithContentRect: rect(-20000., -20000., width, 1000.)
                styleMask: 0usize
                backing: 2usize
                defer: NO];
            let _: () = msg_send![holder, setReleasedWhenClosed: NO];
            let conf: *mut Object = msg_send![class!(WKWebViewConfiguration), new];
            setup(conf);
            let web: *mut Object = msg_send![class!(WKWebView), alloc];
            let web: *mut Object = msg_send![web, initWithFrame: rect(0., 0., width, 1000.) configuration: conf];
            let _: () = msg_send![conf, release];
            let _: () = msg_send![holder, setContentView: web];
            let nil: *mut Object = std::ptr::null_mut();
            let _: *mut Object = msg_send![web, loadHTMLString: ns_string(html) baseURL: nil];
            (holder, web)
        }
    }

    pub(crate) fn close(holder: *mut Object, web: *mut Object) {
        unsafe {
            let _: () = msg_send![holder, setContentView: std::ptr::null_mut::<Object>()];
            let _: () = msg_send![web, release];
            let _: () = msg_send![holder, close];
            let _: () = msg_send![holder, release];
        }
    }

    pub(super) async fn run(html: String, title: String, job: Job, numbers: bool, ns_view: usize, guard: ExportGuard, cx: &mut AsyncApp) -> Result<bool, String> {
        let mut guard = Some(guard);
        let links = matches!(job, Job::Pdf(_)) && html.contains("<a href=");
        if !numbers && !links { return lay_out(html, title, job, ns_view, &mut guard, cx).await }
        let (html, anchors) = if links {
            cx.background_executor().spawn(async move {
                let anchors = pdf_links::Anchors::read(&html);
                (html, anchors)
            }).await
        } else {
            (html, Default::default())
        };
        let print = matches!(job, Job::Print);
        let fail = || crate::settings::text(if print { "打印失败，请重试" } else { "导出失败，请重试" }).to_string();
        let (bare, numbered) = (unique_temp_path("bare", "pdf"), unique_temp_path("numbered", "pdf"));
        let _temps = TempFiles(vec![bare.clone(), numbered.clone()]);
        let to = match &job { Job::Pdf(path) => path.clone(), Job::Print => numbered.clone() };
        match lay_out(html, title.clone(), Job::Pdf(bare.clone()), ns_view, &mut guard, cx).await {
            Ok(true) => {
                let (src, dst) = (bare.clone(), to.clone());
                let pages = cx.background_executor().spawn(async move { finish_pdf(&src, &dst, numbers, &anchors) }).await;
                if pages.is_none() { Err(fail()) } else if print { print_pdf(&to, &title, ns_view, &mut guard, cx).await } else { Ok(true) }
            }
            other => other,
        }
    }

    async fn lay_out(html: String, title: String, job: Job, ns_view: usize, guard: &mut Option<ExportGuard>, cx: &mut AsyncApp) -> Result<bool, String> {
        let width_px = (PAPER.0 - 2. * MARGIN_X) * PX_PER_PT;
        let web_view = OffscreenWebView::new(width_px, &html);
        let started = web_time::Instant::now();
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            let loading: BOOL = unsafe { msg_send![web_view.web(), isLoading] };
            if loading == NO {
                break;
            }
            if started.elapsed() > LOAD_TIMEOUT {
                return Err(crate::settings::text("打印超时，请稍后重试").into());
            }
        }
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let print = matches!(job, Job::Print);
        let (op, parent) = unsafe {
            let shared: *mut Object = msg_send![class!(NSPrintInfo), sharedPrintInfo];
            let info: *mut Object = msg_send![shared, copy];
            let _: () = msg_send![info, setPaperSize: CGSize::new(PAPER.0, PAPER.1)];
            let _: () = msg_send![info, setOrientation: 0isize];
            let _: () = msg_send![info, setLeftMargin: MARGIN_X];
            let _: () = msg_send![info, setRightMargin: MARGIN_X];
            let _: () = msg_send![info, setTopMargin: MARGIN_Y];
            let _: () = msg_send![info, setBottomMargin: MARGIN_Y];
            let _: () = msg_send![info, setHorizontalPagination: 1usize];
            let _: () = msg_send![info, setVerticalPagination: 0usize];
            let _: () = msg_send![info, setHorizontallyCentered: NO];
            let _: () = msg_send![info, setVerticallyCentered: NO];
            if let Job::Pdf(path) = &job {
                let _: () = msg_send![info, setJobDisposition: NSPrintSaveJob];
                let url: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&path.to_string_lossy())];
                let dict: *mut Object = msg_send![info, dictionary];
                let _: () = msg_send![dict, setObject: url forKey: NSPrintJobSavingURL];
            }
            let op: *mut Object = msg_send![web_view.web(), printOperationWithPrintInfo: info];
            let _: () = msg_send![info, release];
            let _: () = msg_send![op, setShowsPrintPanel: if print { YES } else { NO }];
            let _: () = msg_send![op, setShowsProgressPanel: NO];
            let _: () = msg_send![op, setJobTitle: ns_string(&title)];
            let view: *mut Object = msg_send![op, view];
            let _: () = msg_send![view, setFrame: rect(0., 0., width_px, 1000.)];
            let parent = if print && ns_view != 0 { msg_send![ns_view as *mut Object, window] } else { web_view.holder() };
            (op, parent)
        };
        let timeout = (!print).then_some(PDF_TIMEOUT);
        let outcome = unsafe { operate(op, parent, timeout, Some(web_view), None, guard, cx).await };
        outcome.ok_or_else(|| {
            if print {
                crate::settings::text("打印超时，请稍后重试").into()
            } else {
                crate::settings::tr("导出超时，请稍后重试", "Export timed out. Please try again.").into()
            }
        })
    }

    async fn print_pdf(path: &std::path::Path, title: &str, ns_view: usize, guard: &mut Option<ExportGuard>, cx: &mut AsyncApp) -> Result<bool, String> {
        let (op, parent, doc) = unsafe {
            let url: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&path.to_string_lossy())];
            let doc: *mut Object = msg_send![class!(PDFDocument), alloc];
            let doc: *mut Object = msg_send![doc, initWithURL: url];
            if doc.is_null() || ns_view == 0 {
                if !doc.is_null() { let _: () = msg_send![doc, release]; }
                return Err(crate::settings::text("打印失败，请重试").into());
            }
            let doc_handle = ObjcHandle(doc as usize);
            let shared: *mut Object = msg_send![class!(NSPrintInfo), sharedPrintInfo];
            let info: *mut Object = msg_send![shared, copy];
            let _: () = msg_send![info, setPaperSize: CGSize::new(PAPER.0, PAPER.1)];
            let _: () = msg_send![info, setOrientation: 0isize];
            let _: () = msg_send![info, setLeftMargin: 0f64];
            let _: () = msg_send![info, setRightMargin: 0f64];
            let _: () = msg_send![info, setTopMargin: 0f64];
            let _: () = msg_send![info, setBottomMargin: 0f64];
            let op: *mut Object = msg_send![doc, printOperationForPrintInfo: info scalingMode: 2isize autoRotate: YES];
            let _: () = msg_send![info, release];
            if op.is_null() {
                return Err(crate::settings::text("打印失败，请重试").into());
            }
            let _: () = msg_send![op, setShowsPrintPanel: YES];
            let _: () = msg_send![op, setShowsProgressPanel: NO];
            let _: () = msg_send![op, setJobTitle: ns_string(title)];
            let parent: *mut Object = msg_send![ns_view as *mut Object, window];
            (op, parent, doc_handle)
        };
        let outcome = unsafe { operate(op, parent, None, None, Some(doc), guard, cx).await };
        outcome.ok_or_else(|| crate::settings::text("打印超时，请稍后重试").into())
    }

    async unsafe fn operate(
        op: *mut Object,
        parent: *mut Object,
        limit: Option<Duration>,
        web: Option<OffscreenWebView>,
        doc: Option<ObjcHandle>,
        guard: &mut Option<ExportGuard>,
        cx: &mut AsyncApp,
    ) -> Option<bool> {
        if op.is_null() || parent.is_null() {
            return Some(false);
        }
        let completion = DeferredOp::<OpResources>::new();
        let delegate: *mut Object = unsafe { msg_send![delegate_class(), new] };
        let resources = OpResources {
            _delegate: ObjcHandle(delegate as usize),
            _doc: doc,
            _web: web,
            guard: guard.take(),
        };
        let mut lease = OpLease::new(std::sync::Arc::clone(&completion), resources);
        unsafe {
            unsafe extern "C" {
                fn objc_setAssociatedObject(object: *mut Object, key: *const u8, value: *mut Object, policy: usize);
            }
            static DELEGATE: u8 = 0;
            const OBJC_ASSOCIATION_RETAIN_NONATOMIC: usize = 1;
            objc_setAssociatedObject(op, &DELEGATE, delegate, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
            let ctx = std::sync::Arc::into_raw(std::sync::Arc::clone(&completion)) as *mut std::ffi::c_void;
            let _: () = msg_send![op,
                runOperationModalForWindow: parent
                delegate: delegate
                didRunSelector: sel!(printOperationDidRun:success:contextInfo:)
                contextInfo: ctx];
        }
        let started = web_time::Instant::now();
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            let state = completion.state();
            if state != 0 {
                if let Some(mut res) = lease.take() {
                    *guard = res.guard.take();
                }
                return Some(state == 1);
            }
            if limit.is_some_and(|l| started.elapsed() > l) {
                return None;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{CGContextRelease, CGPDFContextBeginPage, CGPDFContextClose, CGPDFContextCreateWithURL, CGPDFContextEndPage, CGPDFContextSetURLForRect, MARGIN_Y, PAPER, ns_string, number_pages, rect};
        use core_graphics::geometry::CGRect;
        use objc::runtime::Object;
        use objc::{class, msg_send, sel, sel_impl};

        fn pdf(path: &std::path::Path) -> *mut Object {
            unsafe {
                let url: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&path.to_string_lossy())];
                let doc: *mut Object = msg_send![class!(PDFDocument), alloc];
                msg_send![doc, initWithURL: url]
            }
        }
        fn words(page: *mut Object) -> String {
            unsafe {
                let s: *mut Object = msg_send![page, string];
                let c: *const std::ffi::c_char = msg_send![s, UTF8String];
                std::ffi::CStr::from_ptr(c).to_string_lossy().trim().to_string()
            }
        }

        #[test]
        fn every_page_gets_its_number_and_keeps_its_size_and_links() {
            let dir = std::env::temp_dir().join(format!("omn-number-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (bare, numbered) = (dir.join("页 a.pdf"), dir.join("页 b.pdf"));
            let sheet = rect(0., 0., PAPER.0, PAPER.1);
            unsafe {
                let url = |s: &str| -> *mut Object { msg_send![class!(NSURL), URLWithString: ns_string(s)] };
                let file: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&bare.to_string_lossy())];
                let c = CGPDFContextCreateWithURL(file, &sheet, std::ptr::null_mut());
                for i in 0..12 {
                    CGPDFContextBeginPage(c, std::ptr::null_mut());
                    if i == 1 { CGPDFContextSetURLForRect(c, url("https://example.com/a"), rect(50., 600., 80., 20.)); }
                    CGPDFContextEndPage(c);
                }
                CGPDFContextClose(c);
                CGContextRelease(c);
                assert_eq!(number_pages(&bare, &numbered), Some(12));
                let doc = pdf(&numbered);
                let n: usize = msg_send![doc, pageCount];
                assert_eq!(n, 12);
                for i in 0..n {
                    let page: *mut Object = msg_send![doc, pageAtIndex: i];
                    assert_eq!(words(page), (i + 1).to_string());
                    let b: CGRect = msg_send![page, boundsForBox: 0isize];
                    assert!((b.size.width - PAPER.0).abs() < 0.5 && (b.size.height - PAPER.1).abs() < 0.5, "{b:?}");
                    let at: CGRect = msg_send![page, characterBoundsAtIndex: 0usize];
                    assert!(at.origin.y > 8. && at.origin.y + at.size.height < MARGIN_Y && (at.origin.x - PAPER.0 / 2.).abs() < 12., "{at:?}");
                }
                let second: *mut Object = msg_send![doc, pageAtIndex: 1usize];
                let notes: *mut Object = msg_send![second, annotations];
                let links: usize = msg_send![notes, count];
                assert_eq!(links, 1);
                let _: () = msg_send![doc, release];
            }
            assert_eq!(number_pages(&dir.join("none.pdf"), &dir.join("c.pdf")), None);
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn sheets_of_any_size_are_numbered() {
            let dir = std::env::temp_dir().join(format!("omn-number-sizes-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (bare, numbered) = (dir.join("a.pdf"), dir.join("b.pdf"));
            let sheets = [(PAPER.1, PAPER.0), (612., 792.), (300., 400.)];
            unsafe {
                let file: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&bare.to_string_lossy())];
                let c = CGPDFContextCreateWithURL(file, std::ptr::null(), std::ptr::null_mut());
                for (w, h) in sheets {
                    let sheet = rect(0., 0., w, h);
                    let data: *mut Object = msg_send![class!(NSData), dataWithBytes: &sheet as *const CGRect length: std::mem::size_of::<CGRect>()];
                    let info: *mut Object = msg_send![class!(NSDictionary), dictionaryWithObject: data forKey: ns_string("MediaBox")];
                    CGPDFContextBeginPage(c, info);
                    CGPDFContextEndPage(c);
                }
                CGPDFContextClose(c);
                CGContextRelease(c);
                std::fs::write(&numbered, "an older export").unwrap();
                assert_eq!(number_pages(&bare, &numbered), Some(3));
                let doc = pdf(&numbered);
                for (i, (w, h)) in sheets.into_iter().enumerate() {
                    let page: *mut Object = msg_send![doc, pageAtIndex: i];
                    assert_eq!(words(page), (i + 1).to_string());
                    let b: CGRect = msg_send![page, boundsForBox: 0isize];
                    assert!((b.size.width - w).abs() < 0.5 && (b.size.height - h).abs() < 0.5, "{b:?}");
                    let at: CGRect = msg_send![page, characterBoundsAtIndex: 0usize];
                    assert!((at.origin.x + at.size.width / 2. - w / 2.).abs() < 6., "{at:?} in {w}");
                }
                let _: () = msg_send![doc, release];
            }
            std::fs::write(&bare, "words").unwrap();
            assert_eq!(number_pages(&bare, &dir.join("c.pdf")), None);
            assert!(!dir.join("c.pdf").exists());
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn finish_pdf_attaches_clickable_links_without_rerendering_and_with_page_numbers() {
            let dir = std::env::temp_dir().join(format!("omn-pdf-links-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (bare, unnumbered, numbered) = (dir.join("bare.pdf"), dir.join("unnumbered.pdf"), dir.join("numbered.pdf"));
            let sheet = rect(0., 0., PAPER.0, PAPER.1);
            unsafe {
                let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
                let file: *mut Object = msg_send![class!(NSURL), fileURLWithPath: ns_string(&bare.to_string_lossy())];
                let c = CGPDFContextCreateWithURL(file, &sheet, std::ptr::null_mut());
                let font: *mut Object = msg_send![class!(NSFont), systemFontOfSize: 14f64];
                let look: *mut Object = msg_send![class!(NSDictionary), dictionaryWithObject: font forKey: ns_string("NSFont")];
                let graphics: *mut Object = msg_send![class!(NSGraphicsContext), graphicsContextWithCGContext: c flipped: objc::runtime::NO];
                CGPDFContextBeginPage(c, std::ptr::null_mut());
                let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
                let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: graphics];
                let _: () = msg_send![ns_string("Visit OhMyNotes today"), drawAtPoint: core_graphics::geometry::CGPoint::new(50., 700.) withAttributes: look];
                let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
                CGPDFContextEndPage(c);
                CGPDFContextClose(c);
                CGContextRelease(c);

                let anchors = super::pdf_links::Anchors::read(
                    r#"<!DOCTYPE html><html><body>Visit <a href="https://example.com/notes">OhMyNotes</a> today</body></html>"#,
                );
                assert_eq!(super::finish_pdf(&bare, &unnumbered, false, &anchors), Some(1));
                assert_eq!(super::finish_pdf(&bare, &numbered, true, &anchors), Some(1));

                for out_path in [&unnumbered, &numbered] {
                    let doc = pdf(out_path);
                    let page: *mut Object = msg_send![doc, pageAtIndex: 0usize];
                    assert!(words(page).contains("OhMyNotes"));
                    let notes: *mut Object = msg_send![page, annotations];
                    let count: usize = msg_send![notes, count];
                    assert_eq!(count, 1, "expected 1 link annotation in {}", out_path.display());
                    let note: *mut Object = msg_send![notes, objectAtIndex: 0usize];
                    let link_url = super::pdf_links::link(note);
                    assert!(!link_url.is_null());
                    let abs: *mut Object = msg_send![link_url, absoluteString];
                    let raw: *const std::ffi::c_char = msg_send![abs, UTF8String];
                    assert_eq!(std::ffi::CStr::from_ptr(raw).to_string_lossy(), "https://example.com/notes");
                    let _: () = msg_send![doc, release];
                }
                let _: () = msg_send![pool, drain];
            }
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) mod webview2 {
    use super::*;
    use std::cell::RefCell;
    use std::fmt::Write as _;
    use std::rc::Rc;
    use web_time::Instant;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler,
        PrintCompletedHandler, PrintToPdfCompletedHandler, ProcessFailedEventHandler,
    };
    use windows::Win32::Foundation::{GlobalFree, HWND, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::UI::Controls::Dialogs::*;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP};
    use windows::core::{HSTRING, Interface, PCWSTR, w};

    const PAPER: (f64, f64) = (595.28 / 72., 841.89 / 72.);
    const MARGIN_X: f64 = 48. / 72.;
    const MARGIN_Y: f64 = 40. / 72.;
    const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
    const PRINT_TIMEOUT: Duration = Duration::from_secs(60);

    pub(crate) type Slot<T> = Rc<RefCell<Option<T>>>;

    pub(crate) async fn wait<T>(slot: &Slot<T>, limit: Option<Duration>, cx: &mut AsyncApp) -> Option<T> {
        let started = Instant::now();
        loop {
            if let Some(v) = slot.borrow_mut().take() {
                return Some(v);
            }
            if limit.is_some_and(|l| started.elapsed() > l) {
                return None;
            }
            cx.background_executor().timer(Duration::from_millis(30)).await;
        }
    }

    struct Choice {
        printer: String,
        copies: i32,
        collate: bool,
        gray: bool,
        duplex: COREWEBVIEW2_PRINT_DUPLEX,
        pages: String,
    }

    fn ask_printer(owner: HWND) -> Result<Option<Choice>, String> {
        let mut ranges = [PRINTPAGERANGE::default(); 16];
        let mut pd = PRINTDLGEXW {
            lStructSize: std::mem::size_of::<PRINTDLGEXW>() as u32,
            hwndOwner: owner,
            Flags: PD_NOSELECTION | PD_NOCURRENTPAGE | PD_USEDEVMODECOPIESANDCOLLATE,
            nMaxPageRanges: ranges.len() as u32,
            lpPageRanges: ranges.as_mut_ptr(),
            nMinPage: 1,
            nMaxPage: 9999,
            nCopies: 1,
            nStartPage: START_PAGE_GENERAL,
            ..Default::default()
        };
        let shown = unsafe { PrintDlgExW(&mut pd) };
        let read = |pd: &PRINTDLGEXW| unsafe {
            let mut c = Choice { printer: String::new(), copies: 1, collate: true, gray: false, duplex: COREWEBVIEW2_PRINT_DUPLEX_DEFAULT, pages: String::new() };
            let names = GlobalLock(pd.hDevNames) as *const DEVNAMES;
            if !names.is_null() {
                let s = (names as *const u16).add((*names).wDeviceOffset as usize);
                c.printer = PCWSTR(s).to_string().unwrap_or_default();
                let _ = GlobalUnlock(pd.hDevNames);
            }
            let mode = GlobalLock(pd.hDevMode) as *const DEVMODEW;
            if !mode.is_null() {
                let m = &*mode;
                if m.dmFields.contains(DM_COPIES) {
                    c.copies = (m.Anonymous1.Anonymous1.dmCopies as i32).max(1);
                }
                if m.dmFields.contains(DM_COLLATE) {
                    c.collate = m.dmCollate == DMCOLLATE_TRUE;
                }
                if m.dmFields.contains(DM_COLOR) {
                    c.gray = m.dmColor == DMCOLOR_MONOCHROME;
                }
                if m.dmFields.contains(DM_DUPLEX) {
                    c.duplex = match m.dmDuplex {
                        DMDUP_SIMPLEX => COREWEBVIEW2_PRINT_DUPLEX_ONE_SIDED,
                        DMDUP_VERTICAL => COREWEBVIEW2_PRINT_DUPLEX_TWO_SIDED_LONG_EDGE,
                        DMDUP_HORIZONTAL => COREWEBVIEW2_PRINT_DUPLEX_TWO_SIDED_SHORT_EDGE,
                        _ => COREWEBVIEW2_PRINT_DUPLEX_DEFAULT,
                    };
                }
                let _ = GlobalUnlock(pd.hDevMode);
            }
            if pd.Flags.contains(PD_PAGENUMS) {
                for r in &ranges[..pd.nPageRanges as usize] {
                    let sep = if c.pages.is_empty() { "" } else { "," };
                    let _ = if r.nFromPage == r.nToPage { write!(c.pages, "{sep}{}", r.nFromPage) } else { write!(c.pages, "{sep}{}-{}", r.nFromPage, r.nToPage) };
                }
            }
            c
        };
        let choice = (shown.is_ok() && pd.dwResultAction == PD_RESULT_PRINT).then(|| read(&pd));
        unsafe {
            for h in [pd.hDevMode, pd.hDevNames] {
                if !h.is_invalid() {
                    let _ = GlobalFree(Some(h));
                }
            }
        }
        shown.map_err(|_| crate::settings::text("打印失败，请重试").to_string())?;
        Ok(choice)
    }

    pub(crate) fn file_url(path: &std::path::Path) -> String {
        let mut url = String::from("file:///");
        for b in path.to_string_lossy().replace('\\', "/").bytes() {
            if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
                url.push(b as char);
            } else {
                let _ = write!(url, "%{b:02X}");
            }
        }
        url
    }

    struct HostWindow(HWND);

    impl Drop for HostWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    struct ControllerGuard(ICoreWebView2Controller);

    impl Drop for ControllerGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.Close();
            }
        }
    }

    pub async fn run(html: String, title: String, job: Job, parent: usize, cx: &mut AsyncApp) -> Result<bool, String> {
        let _ = title;
        let owner = HWND(parent as *mut std::ffi::c_void);
        let print = matches!(job, Job::Print);
        let fail = || crate::settings::text(if print { "打印失败，请重试" } else { "导出失败，请重试" }).to_string();
        let choice = match job {
            Job::Print => match ask_printer(owner)? {
                Some(c) => Some(c),
                None => return Ok(false),
            },
            Job::Pdf(_) => None,
        };
        let page = unique_temp_path("page", "html");
        let _temps = TempFiles(vec![page.clone()]);
        let page_write = page.clone();
        cx.background_executor().spawn(async move { std::fs::write(&page_write, html) }).await.map_err(|_| fail())?;
        let host = unsafe {
            CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), PCWSTR::null(), WS_POPUP, -20000, -20000, 800, 1000, (parent != 0).then_some(owner), None, None, None)
        };
        let Ok(host) = host else {
            return Err(fail());
        };
        let host = HostWindow(host);
        let res = print_in(host.0, &page, job, choice, cx).await;
        res.map_err(|e| e.unwrap_or_else(fail))
    }

    async fn print_in(host: HWND, page: &std::path::Path, job: Job, choice: Option<Choice>, cx: &mut AsyncApp) -> Result<bool, Option<String>> {
        let (env, controller) = controller(host, cx).await?;
        let controller = ControllerGuard(controller);
        print_with(&env, &controller.0, page, job, choice, cx).await
    }

    pub(crate) async fn controller(host: HWND, cx: &mut AsyncApp) -> Result<(ICoreWebView2Environment, ICoreWebView2Controller), Option<String>> {
        let data = fdl_core::app_dirs::local_root().join("WebView2");
        let env_slot: Slot<windows::core::Result<ICoreWebView2Environment>> = Rc::default();
        let s = env_slot.clone();
        let made = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(data.as_os_str()),
                None::<&ICoreWebView2EnvironmentOptions>,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                    *s.borrow_mut() = Some(hr.and_then(|_| env.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            )
        };
        let missing = || Some(crate::settings::text("需要 Microsoft Edge WebView2 运行时").to_string());
        made.map_err(|_| missing())?;
        let env = wait(&env_slot, Some(LOAD_TIMEOUT), cx).await.ok_or(None)?.map_err(|_| missing())?;

        let ctl_slot: Slot<windows::core::Result<ICoreWebView2Controller>> = Rc::default();
        let s = ctl_slot.clone();
        unsafe {
            env.CreateCoreWebView2Controller(
                host,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
                    *s.borrow_mut() = Some(hr.and_then(|_| c.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
                    Ok(())
                })),
            )
            .map_err(|_| None)?;
        }
        let controller = wait(&ctl_slot, Some(LOAD_TIMEOUT), cx).await.ok_or(None)?.map_err(|_| None)?;
        Ok((env, controller))
    }

    async fn print_with(
        env: &ICoreWebView2Environment,
        controller: &ICoreWebView2Controller,
        page: &std::path::Path,
        job: Job,
        choice: Option<Choice>,
        cx: &mut AsyncApp,
    ) -> Result<bool, Option<String>> {
        let web = unsafe {
            let _ = controller.SetBounds(RECT { left: 0, top: 0, right: 800, bottom: 1000 });
            let _ = controller.SetIsVisible(true);
            controller.CoreWebView2().map_err(|_| None)?
        };
        let nav_slot: Slot<bool> = Rc::default();
        let done: Slot<bool> = Rc::default();
        let s = nav_slot.clone();
        let (nav_fail, done_fail) = (nav_slot.clone(), done.clone());
        let mut token = 0i64;
        let mut fail_token = 0i64;
        unsafe {
            let _ = web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                    *nav_fail.borrow_mut() = Some(false);
                    *done_fail.borrow_mut() = Some(false);
                    Ok(())
                })),
                &mut fail_token,
            );
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let mut ok = windows::core::BOOL(0);
                    if let Some(a) = args {
                        let _ = a.IsSuccess(&mut ok);
                    }
                    *s.borrow_mut() = Some(ok.as_bool());
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| None)?;
            web.Navigate(&HSTRING::from(file_url(page))).map_err(|_| None)?;
        }
        match wait(&nav_slot, Some(LOAD_TIMEOUT), cx).await {
            Some(true) => {}
            Some(false) => return Err(None),
            None => return Err(Some(crate::settings::text("打印超时，请稍后重试").to_string())),
        }
        cx.background_executor().timer(Duration::from_millis(300)).await;
        if done.borrow().is_some() {
            return Err(None);
        }

        let settings = unsafe {
            let env6: ICoreWebView2Environment6 = env.cast().map_err(|_| None)?;
            let p = env6.CreatePrintSettings().map_err(|_| None)?;
            let _ = p.SetOrientation(COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT);
            let _ = p.SetPageWidth(PAPER.0);
            let _ = p.SetPageHeight(PAPER.1);
            let _ = p.SetMarginLeft(MARGIN_X);
            let _ = p.SetMarginRight(MARGIN_X);
            let _ = p.SetMarginTop(MARGIN_Y);
            let _ = p.SetMarginBottom(MARGIN_Y);
            let _ = p.SetScaleFactor(1.);
            let _ = p.SetShouldPrintBackgrounds(true);
            let _ = p.SetShouldPrintHeaderAndFooter(false);
            p
        };
        let timeout_err = || Some(crate::settings::text("打印超时，请稍后重试").to_string());
        match job {
            Job::Pdf(path) => {
                let s = done.clone();
                unsafe {
                    let web7: ICoreWebView2_7 = web.cast().map_err(|_| None)?;
                    web7.PrintToPdf(
                        &HSTRING::from(path.as_os_str()),
                        &settings,
                        &PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
                            *s.borrow_mut() = Some(hr.is_ok() && ok);
                            Ok(())
                        })),
                    )
                    .map_err(|_| None)?;
                }
                match wait(&done, Some(PRINT_TIMEOUT), cx).await {
                    Some(true) => Ok(true),
                    Some(false) => Err(None),
                    None => Err(timeout_err()),
                }
            }
            Job::Print => {
                let c = choice.ok_or(None)?;
                let s = done.clone();
                unsafe {
                    let p2: ICoreWebView2PrintSettings2 = settings.cast().map_err(|_| None)?;
                    let _ = p2.SetMediaSize(COREWEBVIEW2_PRINT_MEDIA_SIZE_CUSTOM);
                    let _ = p2.SetPrinterName(&HSTRING::from(c.printer.as_str()));
                    let _ = p2.SetCopies(c.copies);
                    let _ = p2.SetCollation(if c.collate { COREWEBVIEW2_PRINT_COLLATION_COLLATED } else { COREWEBVIEW2_PRINT_COLLATION_UNCOLLATED });
                    let _ = p2.SetColorMode(if c.gray { COREWEBVIEW2_PRINT_COLOR_MODE_GRAYSCALE } else { COREWEBVIEW2_PRINT_COLOR_MODE_COLOR });
                    let _ = p2.SetDuplex(c.duplex);
                    if !c.pages.is_empty() {
                        let _ = p2.SetPageRanges(&HSTRING::from(c.pages.as_str()));
                    }
                    let web16: ICoreWebView2_16 = web.cast().map_err(|_| None)?;
                    web16
                        .Print(
                            &settings,
                            &PrintCompletedHandler::create(Box::new(move |hr, status| {
                                *s.borrow_mut() = Some(hr.is_ok() && status == COREWEBVIEW2_PRINT_STATUS_SUCCEEDED);
                                Ok(())
                            })),
                        )
                        .map_err(|_| None)?;
                }
                match wait(&done, Some(PRINT_TIMEOUT), cx).await {
                    Some(true) => Ok(true),
                    Some(false) => Err(None),
                    None => Err(timeout_err()),
                }
            }
        }
    }
}

#[cfg(test)]
mod guard_tests {
    use super::{DeferredOp, ExportGuard, OpLease, TempFiles, unique_temp_path};
    use std::sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}};

    static GUARD_LOCK: Mutex<()> = Mutex::new(());

    struct DropProbe {
        cleaned: Arc<AtomicUsize>,
        _guard: ExportGuard,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.cleaned.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn temp_paths_are_unique_and_export_guard_is_single_flight() {
        let _lock = GUARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let a = unique_temp_path("page", "html");
        let b = unique_temp_path("page", "html");
        assert_ne!(a, b);
        assert!(a.to_string_lossy().ends_with("-page.html"));
        let g = ExportGuard::acquire().expect("first guard");
        assert!(ExportGuard::acquire().is_none(), "second concurrent export blocked");
        drop(g);
        assert!(ExportGuard::acquire().is_some(), "guard released on drop");
    }

    #[test]
    fn temp_files_drop_guard_removes_created_files() {
        let dir = fdl_core::vfs::TestDir::new("omn-print-raii");
        let a = dir.join("bare.pdf");
        let b = dir.join("numbered.pdf");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        {
            let _temps = TempFiles(vec![a.clone(), b.clone()]);
            assert!(a.exists() && b.exists());
        }
        assert!(!a.exists() && !b.exists());
    }

    #[test]
    fn abandoned_op_holds_export_guard_until_late_callback_and_cleans_up_once() {
        let _lock = GUARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cleaned = Arc::new(AtomicUsize::new(0));
        let op = DeferredOp::<DropProbe>::new();
        let guard = ExportGuard::acquire().expect("acquire");
        {
            let _lease = OpLease::new(Arc::clone(&op), DropProbe { cleaned: Arc::clone(&cleaned), _guard: guard });
        }
        assert_eq!(cleaned.load(Ordering::SeqCst), 0, "resources stay alive while OS op is still running");
        assert!(ExportGuard::acquire().is_none(), "post-timeout overlap must stay blocked until callback");
        drop(op.finish(false));
        assert_eq!(cleaned.load(Ordering::SeqCst), 1, "late callback drops resources once");
        assert!(ExportGuard::acquire().is_some(), "guard releases once late callback finishes");
    }

    #[test]
    fn completed_op_before_lease_drop_cleans_up_immediately_without_double_drop() {
        let _lock = GUARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cleaned = Arc::new(AtomicUsize::new(0));
        let op = DeferredOp::<DropProbe>::new();
        let guard = ExportGuard::acquire().expect("acquire");
        let lease = OpLease::new(Arc::clone(&op), DropProbe { cleaned: Arc::clone(&cleaned), _guard: guard });
        assert!(op.finish(true).is_none());
        assert_eq!(op.state(), 1);
        assert_eq!(cleaned.load(Ordering::SeqCst), 0);
        drop(lease);
        assert_eq!(cleaned.load(Ordering::SeqCst), 1);
        assert!(ExportGuard::acquire().is_some());
    }

    #[test]
    fn normal_completion_returns_guard_to_caller_on_take() {
        let _lock = GUARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cleaned = Arc::new(AtomicUsize::new(0));
        let op = DeferredOp::<DropProbe>::new();
        let guard = ExportGuard::acquire().expect("acquire");
        let mut lease = OpLease::new(Arc::clone(&op), DropProbe { cleaned: Arc::clone(&cleaned), _guard: guard });
        assert!(op.finish(true).is_none());
        let taken = lease.take().expect("taken on completion");
        drop(lease);
        assert_eq!(cleaned.load(Ordering::SeqCst), 0);
        assert!(ExportGuard::acquire().is_none());
        drop(taken);
        assert_eq!(cleaned.load(Ordering::SeqCst), 1);
        assert!(ExportGuard::acquire().is_some());
    }
}
