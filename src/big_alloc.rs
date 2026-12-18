use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(unix)]
use std::ffi::c_void;
#[cfg(feature = "devtools")]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub struct Alloc;

#[cfg(feature = "devtools")]
static TRACK_ALLOCS: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "devtools")]
static ALLOC_OPS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "devtools")]
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "devtools")]
static REALLOC_OPS: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "devtools")]
pub fn set_track_allocs(on: bool) {
    TRACK_ALLOCS.store(on, Ordering::Relaxed);
}

#[cfg(feature = "devtools")]
pub fn reset_alloc_stats() {
    ALLOC_OPS.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    REALLOC_OPS.store(0, Ordering::Relaxed);
}

#[cfg(feature = "devtools")]
pub fn alloc_stats() -> (u64, u64, u64) {
    (
        ALLOC_OPS.load(Ordering::Relaxed),
        ALLOC_BYTES.load(Ordering::Relaxed),
        REALLOC_OPS.load(Ordering::Relaxed),
    )
}

#[cfg(feature = "devtools")]
#[inline]
fn record_alloc(size: usize) {
    if TRACK_ALLOCS.load(Ordering::Relaxed) {
        ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(size as u64, Ordering::Relaxed);
    }
}

#[cfg(feature = "devtools")]
#[inline]
fn record_realloc(size: usize) {
    if TRACK_ALLOCS.load(Ordering::Relaxed) {
        ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
        REALLOC_OPS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(size as u64, Ordering::Relaxed);
    }
}

#[cfg(unix)]
const BIG: usize = 1 << 20;
#[cfg(unix)]
const PROT_READ_WRITE: i32 = 0x1 | 0x2;
#[cfg(unix)]
const MAP_PRIVATE: i32 = 0x2;
#[cfg(all(unix, target_vendor = "apple"))]
const MAP_ANON: i32 = 0x1000;
#[cfg(all(unix, not(target_vendor = "apple")))]
const MAP_ANON: i32 = 0x20;

#[cfg(unix)]
unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

#[cfg(unix)]
fn big(l: &Layout) -> bool { l.size() >= BIG && l.align() <= 4096 }

#[cfg(unix)]
unsafe fn map(size: usize) -> *mut u8 {
    let p = unsafe { mmap(std::ptr::null_mut(), size, PROT_READ_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0) };
    if p as isize == -1 { std::ptr::null_mut() } else { p as *mut u8 }
}

unsafe impl GlobalAlloc for Alloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        #[cfg(feature = "devtools")]
        record_alloc(l.size());
        #[cfg(unix)]
        if big(&l) { return unsafe { map(l.size()) }; }
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        #[cfg(feature = "devtools")]
        record_alloc(l.size());
        #[cfg(unix)]
        if big(&l) { return unsafe { map(l.size()) }; }
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        #[cfg(unix)]
        if big(&l) {
            unsafe { munmap(p as *mut c_void, l.size()); }
            return;
        }
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        #[cfg(unix)]
        {
            let to = unsafe { Layout::from_size_align_unchecked(size, l.align()) };
            if !big(&l) && !big(&to) {
                #[cfg(feature = "devtools")]
                record_realloc(size);
                return unsafe { System.realloc(p, l, size) };
            }
            #[cfg(feature = "devtools")]
            if TRACK_ALLOCS.load(Ordering::Relaxed) {
                REALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            }
            let q = unsafe { self.alloc(to) };
            if !q.is_null() {
                unsafe { std::ptr::copy_nonoverlapping(p, q, l.size().min(size)); self.dealloc(p, l); }
            }
            q
        }
        #[cfg(not(unix))]
        {
            #[cfg(feature = "devtools")]
            record_realloc(size);
            unsafe { System.realloc(p, l, size) }
        }
    }
}
