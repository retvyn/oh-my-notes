use fdl_core::vfs::PathExt as _;
use super::core::{DropPlace, EditKind, Pos, Selection, TITLE};
use super::overlays::{Probe, at};
use super::render::{Env, R};
use super::view::{Editor, EditorEvent};
use crate::store::image_path;
use crate::model::*;
use crate::store::Store;
use crate::editor_theme::{self as theme, Theme, craft};
use crate::editor_ui::{ROW_RADIUS, TipExt, ToastKind, icon};
use crate::design::toolbar::{TOOLBAR_H, toolbar_layout, w as tw};
use crate::design::{Button, ButtonGroupSeparator, ButtonSize, Toggle, Toolbar};
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;
use crate::design::Pointer;

pub(super) const MIN: f32 = 32.;
const FALLBACK: (f32, f32) = (480., 270.);
const FORMATS: [&str; 6] = ["jpeg", "jpg", "png", "gif", "webp", "bmp"];

fn takes(ext: &str) -> bool { FORMATS.contains(&ext) || is_svg_ext(ext) }

pub(super) const PICKABLE: [&str; 7] = ["jpeg", "jpg", "png", "gif", "webp", "bmp", "svg"];

fn is_svg_ext(ext: &str) -> bool { matches!(ext, "svg" | "svg+xml") }

fn is_image_name(p: &Path) -> bool {
    p.extension().and_then(|s| s.to_str()).is_some_and(|e| takes(&e.to_ascii_lowercase()))
}

pub(super) fn is_svg_text(t: &str) -> bool {
    let t = t.trim();
    let body = t.strip_prefix("<?xml").and_then(|r| r.split_once("?>")).map_or(t, |(_, r)| r.trim_start());
    body.starts_with("<svg") && t.ends_with("</svg>") && svg_size(t.as_bytes()).is_some()
}

fn svg_fonts() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    static DB: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> = std::sync::OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        std::sync::Arc::new(db)
    }).clone()
}

pub(super) fn svg_tree(bytes: &[u8]) -> Option<resvg::usvg::Tree> {
    let opt = resvg::usvg::Options { fontdb: svg_fonts(), ..Default::default() };
    resvg::usvg::Tree::from_data(bytes, &opt).ok()
}

fn svg_size(bytes: &[u8]) -> Option<(f32, f32)> {
    let opt = resvg::usvg::Options::default();
    let s = resvg::usvg::Tree::from_data(bytes, &opt).ok()?.size();
    (s.width() >= 1. && s.height() >= 1.).then(|| (s.width(), s.height()))
}

pub(crate) fn svg_to_png(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    let tree = svg_tree(bytes).ok_or(BAD_DIMS)?;
    if !tree.root().has_children() { return Err(BAD_DIMS) }
    let size = tree.size();
    let long = size.width().max(size.height());
    if long < 1. { return Err(BAD_DIMS) }
    let scale = (2. * long).clamp(512., 4096.) / long;
    let (w, h) = (((size.width() * scale).round() as u32).max(1), ((size.height() * scale).round() as u32).max(1));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or(BAD_DIMS)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8 }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(w, h, rgba).ok_or(BAD_DIMS)?.write_to(&mut png, image::ImageFormat::Png).map_err(|_| BAD_DIMS)?;
    Ok(png.into_inner())
}
const MAX_BYTES: u64 = 20 * 1024 * 1024;
pub(super) const BAD_FORMAT: &str = "图片格式仅支持 jpeg、jpg、png、gif、webp、bmp";
const BAD_DIMS: &str = "识别图片宽高失败";
const TOO_BIG: &str = "上传图片大小不能超过 20 MB";
const FULL: [f32; 4] = [0., 0., 1., 1.];
const FADE: f32 = 0.2;
const RADIUS: f32 = 5.;

fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

fn ease_out(k: f32) -> f32 {
    1. - (1. - k).powi(3)
}

actions!(image_viewer, [LbClose, LbPrev, LbNext, LbZoomIn, LbZoomOut, LbToggle, LbFit, LbRotate, LbUndo, LbRedo]);

pub(crate) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some("Lightbox");
    let no_input = Some("Lightbox && !TextField");
    vec![
        KeyBinding::new("escape", LbClose, c),
        KeyBinding::new("left", LbPrev, no_input),
        KeyBinding::new("right", LbNext, no_input),
        KeyBinding::new("up", LbZoomIn, no_input),
        KeyBinding::new("cmd-=", LbZoomIn, c),
        KeyBinding::new("cmd-+", LbZoomIn, c),
        KeyBinding::new("down", LbZoomOut, no_input),
        KeyBinding::new("cmd--", LbZoomOut, c),
        KeyBinding::new("cmd-0", LbToggle, c),
        KeyBinding::new("cmd-1", LbToggle, c),
        KeyBinding::new("space", LbFit, no_input),
        KeyBinding::new("r", LbRotate, no_input),
        KeyBinding::new("cmd-z", LbUndo, no_input),
        KeyBinding::new("cmd-shift-z", LbRedo, no_input),
        KeyBinding::new("cmd-y", LbRedo, no_input),
    ]
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

#[derive(Clone, Copy, PartialEq)]
enum Remote {
    Queued,
    Pending,
    Failed,
}

enum Src {
    Local(PathBuf),
    Missing,
    Pending,
    Failed,
    Blocked,
}

struct Resize {
    id: BlockId,
    from_x: Pixels,
    start_w: f32,
    dir: f32,
    mul: f32,
    max: f32,
    aspect: f32,
    changed: bool,
    cursor: CursorStyle,
}

struct CropDrag {
    hx: i8,
    hy: i8,
    moving: bool,
    from: Point<Pixels>,
    start: [f32; 4],
    size: (f32, f32),
    cursor: CursorStyle,
}

struct CropEdit {
    id: BlockId,
    rect: [f32; 4],
    drag: Option<CropDrag>,
}

pub(super) struct Lightbox {
    ids: Vec<BlockId>,
    ix: usize,
    scale: f32,
    tx: f32,
    ty: f32,
    vp: (f32, f32),
    need_fit: bool,
    rot: u8,
    orig: bool,
    opened: Instant,
    closing: Option<Instant>,
    chrome: bool,
    chrome_t: Instant,
    last_move: Instant,
    press: Option<(Point<Pixels>, f32, f32)>,
    moved: bool,
    rotated: Option<(u8, BlockId, Option<Arc<RenderImage>>)>,
    thumbs: RefCell<HashMap<PathBuf, Option<Arc<RenderImage>>>>,
    fit: f32,
    diagram: Option<crate::mermaid::Diagram>,
    diagram_hi: Option<Option<Arc<RenderImage>>>,
    diagram_gen: u64,
    diagram_dark: bool,
    pub(super) annotator: Option<super::image_annotate::AnnotatorState>,
}

fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        l => crate::l10n::get(l, zh).unwrap_or(en),
    }
}

fn resolve_annotate_vault_root(doc_dir: Option<&Path>, image_path: &Path, active_dir: PathBuf) -> PathBuf {
    if image_path.starts_with(&active_dir) {
        return active_dir;
    }
    if let Some(dir) = doc_dir {
        if let Some(vault) = dir
            .ancestors()
            .find(|a| a.join(".obsidian").fs_is_dir())
            .filter(|a| image_path.starts_with(a))
        {
            return vault.to_path_buf();
        }
        if image_path.starts_with(dir) {
            return dir.to_path_buf();
        }
        if let Some(parent) = dir.parent().filter(|p| image_path.starts_with(p)) {
            return parent.to_path_buf();
        }
    }
    image_path.parent().map(Path::to_path_buf).unwrap_or(active_dir)
}

fn is_animated_gif(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("gif") {
        return false;
    }
    let Ok(bytes) = fdl_core::vfs::read(path) else { return false };
    use image::AnimationDecoder as _;
    let Ok(dec) = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)) else { return false };
    dec.into_frames().take(2).count() > 1
}

fn is_annotatable_src(src: &str, read_only: bool, on_disk_exists: bool) -> bool {
    let ext = Path::new(src)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    !read_only
        && !src.starts_with("http://")
        && !src.starts_with("https://")
        && !matches!(ext.as_deref(), Some("svg" | "svg+xml"))
        && on_disk_exists
}

fn can_annotate_src(img: &ImageUi, src: &str, read_only: bool) -> bool {
    let Some((path, exists)) = img.on_disk(src) else { return false };
    is_annotatable_src(src, read_only, exists)
        && !path.extension().and_then(|e| e.to_str()).is_some_and(|e| is_svg_ext(&e.to_ascii_lowercase()))
        && !is_animated_gif(&path)
}

fn invalidate_cached_picture(path: &Path, window: &mut Window, cx: &mut App) {
    if let Some(e) = PICTURES.with(|p| p.get().cloned()) {
        let map = e.read(cx).0.clone();
        let mut map = map.borrow_mut();
        let keys: Vec<Resource> = map
            .iter()
            .filter(|(_, s)| s.path.as_deref() == Some(path))
            .map(|(r, _)| r.clone())
            .collect();
        for r in keys {
            if let Some(Slot { image: Some(Ok(im)), .. }) = map.remove(&r) {
                let _ = window.drop_image(im);
            }
        }
    }
    if let Ok(mut guard) = TINY.lock()
        && let Some(map) = guard.as_mut()
    {
        map.remove(path);
    }
}

pub struct ImageUi {
    dims: RefCell<HashMap<PathBuf, Option<(f32, f32)>>>,
    pub(super) boxes: Rc<RefCell<HashMap<BlockId, Bounds<Pixels>>>>,
    containers: RefCell<HashMap<BlockId, f32>>,
    pub(super) hover: Option<BlockId>,
    pub(super) caption_focus: Option<BlockId>,
    resize: Option<Resize>,
    crop: Option<CropEdit>,
    pub(super) lightbox: Option<Lightbox>,
    press_open: Option<BlockId>,
    lb_focus: FocusHandle,
    chrome_task: Option<Task<()>>,
    pub(super) window: AnyWindowHandle,
    remote: RefCell<HashMap<String, Remote>>,
    remote_dir: PathBuf,
    pub(super) generation: u64,
    retried: HashMap<String, Instant>,
    pub(super) file_drop: Option<(BlockId, DropPlace, Bounds<Pixels>, Option<bool>)>,
}

type Decoded = Result<Arc<RenderImage>, ImageCacheError>;

struct Slot { path: Option<Arc<Path>>, image: Option<Decoded>, used: Instant, windows: HashMap<WindowId, Instant>, generation: Arc<()>, waiters: Vec<EntityId>, ready: Option<Instant>, whole: bool, wanted: Arc<AtomicU64> }

pub struct DocImages(Rc<RefCell<HashMap<Resource, Slot>>>, u8, bool);

impl DocImages {
    fn keep_sweeping(&mut self, cx: &mut App) {
        if std::mem::replace(&mut self.2, true) { return }
        let Some(e) = PICTURES.with(|p| p.get().cloned()) else { return };
        cx.spawn(async move |cx| loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let go_on = e.update(cx, |c, cx| {
                let _s = crate::devtools::span("image-sweep");
                c.sweep(cx);
                c.2 = !c.0.borrow().is_empty() || c.1 > 0 || DECODED.load(std::sync::atomic::Ordering::Relaxed);
                c.2
            });
            if !go_on { break }
        }).detach();
    }
}

thread_local! {
    static PICTURES: std::cell::OnceCell<Entity<DocImages>> = const { std::cell::OnceCell::new() };
    static FRAMES: RefCell<HashMap<WindowId, Instant>> = RefCell::default();
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(2.) };
    static KEYS: RefCell<HashMap<SharedUri, (Arc<Path>, u32)>> = RefCell::default();
}

static DECODERS: std::sync::LazyLock<async_lock::Semaphore> = std::sync::LazyLock::new(|| {
    async_lock::Semaphore::new(std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 4))
});
static EXTRA: std::sync::LazyLock<async_lock::Semaphore> = std::sync::LazyLock::new(|| {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get());
    let base = (n / 2).clamp(2, 4);
    async_lock::Semaphore::new(n.saturating_sub(2).clamp(base, 10) - base)
});
static BOOST: AtomicU64 = AtomicU64::new(0);
static QUEUE: std::sync::Mutex<Vec<Job>> = std::sync::Mutex::new(Vec::new());
static SEQ: AtomicU64 = AtomicU64::new(0);
static RANKS: std::sync::Mutex<Option<HashMap<Arc<Path>, u32>>> = std::sync::Mutex::new(None);
static TINY: std::sync::Mutex<Option<HashMap<Arc<Path>, (Arc<RenderImage>, Hsla, Instant, bool)>>> = std::sync::Mutex::new(None);
const TINY_MAX: usize = 4000;
const TINY_SIDE: u32 = 24;
const TINY_IN_ATLAS: Duration = Duration::from_secs(2);
static FRAME_MS: std::sync::Mutex<Vec<(WindowId, u64)>> = std::sync::Mutex::new(Vec::new());
static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
fn ms() -> u64 { START.elapsed().as_millis() as u64 }

type Work = Result<(Arc<Path>, u32), std::pin::Pin<Box<dyn std::future::Future<Output = Decoded> + Send>>>;
struct Job { seq: u64, work: Work, slot: std::sync::Weak<()>, wanted: Arc<AtomicU64>, window: WindowId, out: Arc<async_lock::OnceCell<Option<Decoded>>> }

async fn run_next() {
    let extra = if BOOST.load(Ordering::Relaxed) > ms() { EXTRA.try_acquire() } else { None };
    let _permit = match extra { Some(p) => p, None => DECODERS.acquire().await };
    let job = {
        let mut q = QUEUE.lock().unwrap();
        let ranks = RANKS.lock().unwrap();
        let rank = |j: &Job| match (&j.work, ranks.as_ref()) { (Ok((p, _)), Some(r)) => r.get(p).copied().unwrap_or(u32::MAX), _ => u32::MAX };
        q.iter().enumerate().min_by_key(|(_, j)| (rank(j), j.seq)).map(|(i, _)| i).map(|i| q.swap_remove(i))
    };
    let Some(job) = job else { return };
    let frame = FRAME_MS.lock().unwrap().iter().find(|(w, _)| *w == job.window).map_or(0, |f| f.1);
    let skip = job.slot.strong_count() == 0 || job.wanted.load(Ordering::Relaxed) < frame;
    let d = if skip { None } else { Some(match job.work { Ok((p, c)) => decode_kept(&p, c), Err(fut) => fut.await }) };
    if d.is_some() { DECODED.store(true, Ordering::Relaxed); }
    let _ = job.out.set(d).await;
}
static DECODED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const UNUSED: Duration = Duration::from_secs(30);

pub fn init_pictures(cx: &mut App) {
    let e = cx.new(|_| DocImages(Rc::default(), 0, false));
    PICTURES.with(|p| { let _ = p.set(e); });
}

pub fn frame_drawn(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    FRAMES.with(|f| f.borrow_mut().insert(id, Instant::now()));
    { let mut f = FRAME_MS.lock().unwrap(); let t = ms(); match f.iter_mut().find(|(w, _)| *w == id) { Some(e) => e.1 = t, None => f.push((id, t)) } }
    SCALE.with(|s| s.set(window.scale_factor()));
    let missing = window.take_missing_images();
    if missing.is_empty() { return }
    let Some(e) = PICTURES.with(|p| p.get().cloned()) else { return };
    let map = e.read(cx).0.clone();
    let mut map = map.borrow_mut();
    let keys: Vec<Resource> = map.iter().filter(|(_, s)| matches!(&s.image, Some(Ok(im)) if im.is_hollow() && missing.contains(&im.id))).map(|(r, _)| r.clone()).collect();
    for r in keys {
        if let Some(Slot { image: Some(Ok(im)), .. }) = map.remove(&r) { cx.defer(move |cx| cx.drop_image(im, None)); }
    }
}

#[cfg(feature = "devtools")]
pub fn forget_uploads(window: &mut Window, cx: &mut App) -> usize {
    let Some(e) = PICTURES.with(|p| p.get().cloned()) else { return 0 };
    let map = e.read(cx).0.clone();
    let ims: Vec<_> = map.borrow().values().filter_map(|s| match &s.image { Some(Ok(im)) if im.is_hollow() => Some(im.clone()), _ => None }).collect();
    for im in &ims { let _ = window.drop_image(im.clone()); }
    window.refresh();
    ims.len()
}

fn cap(px: f32) -> u32 {
    if px.is_nan() || px <= 0. || px >= 8192. { return 0 }
    let step = if px <= 1024. { 128. } else { 512. };
    ((px / step).ceil() * step) as u32
}

pub fn picture(path: &Path, long: f32) -> Img {
    let cap = cap(long * SCALE.with(|s| s.get()));
    let uri = SharedUri::from(format!("docpic:{cap}:{}", path.display()));
    KEYS.with(|k| { k.borrow_mut().entry(uri.clone()).or_insert_with(|| (Arc::from(path), cap)); });
    let im = img(uri);
    match PICTURES.with(|p| p.get().cloned()) { Some(e) => im.image_cache(&e).load_visible_only(), None => im }
}

pub fn picture_eager(path: &Path, long: f32) -> Img {
    let cap = cap(long * SCALE.with(|s| s.get()));
    let uri = SharedUri::from(format!("docpic:{cap}:{}", path.display()));
    KEYS.with(|k| { k.borrow_mut().entry(uri.clone()).or_insert_with(|| (Arc::from(path), cap)); });
    let im = img(uri);
    match PICTURES.with(|p| p.get().cloned()) { Some(e) => im.image_cache(&e), None => im }
}

pub fn board_picture(path: &Path, long: f32, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    let cap = cap(long * window.scale_factor());
    let uri = SharedUri::from(format!("docpic:{cap}:{}", path.display()));
    KEYS.with(|k| { k.borrow_mut().entry(uri.clone()).or_insert_with(|| (Arc::from(path), cap)); });
    let e = PICTURES.with(|p| p.get().cloned())?;
    e.update(cx, |c, cx| c.load(&Resource::Uri(uri), window, cx))?.ok()
}

pub fn boost_decoders() { BOOST.store(ms() + 1000, Ordering::Relaxed); }

pub fn rank_pictures(ranks: HashMap<Arc<Path>, u32>) { *RANKS.lock().unwrap() = Some(ranks); }

pub fn tiny(path: &Path) -> Option<(Arc<RenderImage>, Hsla)> {
    let mut t = TINY.lock().unwrap();
    let e = t.as_mut()?.get_mut(path)?;
    e.2 = Instant::now();
    e.3 = true;
    Some((e.0.clone(), e.1))
}

pub fn picture_ready(path: &Path, long: f32, cx: &App) -> Option<Instant> {
    let cap = cap(long * SCALE.with(|s| s.get()));
    let uri = SharedUri::from(format!("docpic:{cap}:{}", path.display()));
    let e = PICTURES.with(|p| p.get().cloned())?;
    let map = e.read(cx).0.clone();
    let map = map.borrow();
    if let Some(s) = map.get(&Resource::Uri(uri)) && s.image.is_some() { return Some(s.ready.unwrap_or(*START)) }
    map.values().any(|s| s.path.as_deref() == Some(path) && matches!(s.image, Some(Ok(_)))).then_some(*START)
}

fn decode_kept(path: &Path, cap: u32) -> Decoded {
    if let Some(moving) = animated_webp(path, cap) { return Ok(moving) }
    let (im, w, _) = shrunk(path, cap)?;
    if cap > 0 {
        let mut t = im.thumbnail(TINY_SIDE, TINY_SIDE).into_rgba8();
        let n = (t.width() * t.height()).max(1) as u64;
        let sum = t.pixels().fold([0u64; 3], |s, p| [s[0] + p[0] as u64, s[1] + p[1] as u64, s[2] + p[2] as u64]);
        let mean: Hsla = gpui::Rgba { r: (sum[0] / n) as f32 / 255., g: (sum[1] / n) as f32 / 255., b: (sum[2] / n) as f32 / 255., a: 1. }.into();
        for px in t.as_chunks_mut::<4>().0 { px.swap(0, 2); }
        let small = Arc::new(RenderImage::new(vec![image::Frame::new(t)]));
        TINY.lock().unwrap().get_or_insert_with(HashMap::new).insert(Arc::from(path), (small, mean, Instant::now(), false));
    }
    finish(im, w)
}

fn animated_webp(path: &Path, cap: u32) -> Option<Arc<RenderImage>> {
    use image::{AnimationDecoder as _, ImageDecoder as _};
    let mut head = [0u8; 21];
    std::io::Read::read_exact(&mut fdl_core::vfs::File::open(path).ok()?, &mut head).ok()?;
    if !(head.starts_with(b"RIFF") && &head[8..16] == b"WEBPVP8X" && head[20] & 0x02 != 0) { return None }
    let bytes = fdl_core::vfs::read(path).ok()?;
    let mut d = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(&bytes)).ok()?;
    if !d.has_animation() { return None }
    let _ = d.set_background_color(image::Rgba([0, 0, 0, 0]));
    let (w, h) = d.dimensions();
    let k = if cap > 0 { (cap as f64 / w.max(h).max(1) as f64).min(1.) } else { 1. };
    let (sw, sh) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    let mut frames = vec![];
    for f in d.into_frames() {
        let f = f.ok()?;
        let delay = f.delay();
        let mut im = f.into_buffer();
        if k < 1. { im = image::imageops::thumbnail(&im, sw, sh); }
        for px in im.as_chunks_mut::<4>().0 { px.swap(0, 2); }
        frames.push(image::Frame::from_parts(im, 0, 0, delay));
    }
    if frames.is_empty() { return None }
    Some(Arc::new(RenderImage::new(frames).with_scale_factor(sw as f32 / w.max(1) as f32)))
}

fn finish(im: image::DynamicImage, w: u32) -> Decoded {
    let mut rgba = im.into_rgba8();
    for px in rgba.as_chunks_mut::<4>().0 { px.swap(0, 2); }
    let scale = rgba.width() as f32 / w.max(1) as f32;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]).with_scale_factor(scale)))
}

pub fn decode_rgba(path: &Path, cap: u32) -> Option<image::RgbaImage> { shrunk(path, cap).ok().map(|(im, _, _)| im.into_rgba8()) }

pub(crate) fn orientation_of(bytes: &[u8]) -> image::metadata::Orientation {
    use image::{ImageDecoder as _, metadata::Orientation};
    let o = if bytes.starts_with(&[0xFF, 0xD8]) { jpeg_exif(bytes).and_then(Orientation::from_exif_chunk) }
        else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") { image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok().and_then(|r| r.into_decoder().ok()).and_then(|mut d| d.orientation().ok()) }
        else { None };
    o.unwrap_or(Orientation::NoTransforms)
}

fn jpeg_exif(b: &[u8]) -> Option<&[u8]> {
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xFF {
        let (marker, len) = (b[i + 1], u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize);
        if marker == 0xDA || len < 2 { return None }
        let seg = b.get(i + 4..i + 2 + len)?;
        if marker == 0xE1 && let Some(tiff) = seg.strip_prefix(b"Exif\0\0") { return Some(tiff) }
        i += 2 + len;
    }
    None
}

fn exif_thumb(tiff: &[u8]) -> Option<&[u8]> {
    let le = match tiff.get(..4)? { b"II*\0" => true, b"MM\0*" => false, _ => return None };
    let u16_at = |i: usize| tiff.get(i..i + 2).map(|b| { let b = [b[0], b[1]]; (if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }) as usize });
    let u32_at = |i: usize| tiff.get(i..i + 4).map(|b| { let b = [b[0], b[1], b[2], b[3]]; (if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) as usize });
    let first = u32_at(4)?;
    let second = u32_at(first.checked_add(2 + u16_at(first)? * 12)?)?;
    if second == 0 { return None }
    let tag = |t: usize| (0..u16_at(second)?).map(|i| second + 2 + i * 12).find(|&e| u16_at(e) == Some(t)).and_then(|e| u32_at(e + 8));
    let (at, len) = (tag(0x0201)?, tag(0x0202)?);
    tiff.get(at..at.checked_add(len)?).filter(|b| b.starts_with(&[0xFF, 0xD8]))
}

fn camera_thumb(path: &Path) -> Option<image::DynamicImage> {
    let (pw, ph) = shown_dims(path)?;
    let mut head = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(fdl_core::vfs::File::open(path).ok()?, 128 * 1024), &mut head).ok()?;
    if !head.starts_with(&[0xFF, 0xD8]) { return None }
    let thumb = exif_thumb(jpeg_exif(&head)?)?;
    let (mut im, _, _) = std::panic::catch_unwind(|| decode_jpeg(thumb, 512)).ok().flatten()?;
    im.apply_orientation(orientation_of(&head));
    let (a, b) = (im.width() as f32 / im.height().max(1) as f32, pw as f32 / ph.max(1) as f32);
    ((a / b - 1.).abs() < 0.04).then_some(im)
}

pub(crate) fn turns(o: image::metadata::Orientation) -> bool {
    use image::metadata::Orientation::*;
    matches!(o, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH)
}

pub(crate) fn shown_dims(path: &Path) -> Option<(u32, u32)> {
    let f = fdl_core::vfs::File::open(path).ok()?;
    let (w, h) = image::ImageReader::new(std::io::BufReader::new(f)).with_guessed_format().ok()?.into_dimensions().ok()?;
    let mut head = vec![];
    if let Ok(f) = fdl_core::vfs::File::open(path) { let _ = std::io::Read::read_to_end(&mut std::io::Read::take(f, 256 * 1024), &mut head); }
    Some(if turns(orientation_of(&head)) { (h, w) } else { (w, h) })
}

pub(crate) fn decode_shown(path: &Path) -> Option<image::DynamicImage> {
    let bytes = fdl_core::vfs::read(path).ok()?;
    let mut im = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?.decode().ok()?;
    im.apply_orientation(orientation_of(&bytes));
    Some(im)
}

fn shrunk(path: &Path, cap: u32) -> Result<(image::DynamicImage, u32, u32), ImageCacheError> {
    let (im, w, h) = match if cap > 0 { decode_png(path, cap) } else { None } {
        Some(p) => p,
        None => {
            let bytes = fdl_core::vfs::read(path)?;
            if is_svg(&bytes) { return svg_pixels(&bytes, cap).ok_or(ImageCacheError::Other(Arc::new(anyhow::anyhow!("svg")))); }
            let format = image::guess_format(&bytes)?;
            let jpeg = if format == image::ImageFormat::Jpeg && cap > 0 {
                std::panic::catch_unwind(|| decode_jpeg(&bytes, cap)).ok().flatten()
            } else { None };
            let (mut im, w, h) = match jpeg {
                Some(j) => j,
                None => { let im = image::load_from_memory_with_format(&bytes, format)?; let (w, h) = (im.width(), im.height()); (im, w, h) }
            };
            let o = orientation_of(&bytes);
            im.apply_orientation(o);
            if turns(o) { (im, h, w) } else { (im, w, h) }
        }
    };
    let long = w.max(h);
    let im = if cap > 0 && im.width().max(im.height()) > cap {
        let k = cap as f64 / long as f64;
        let small = im.thumbnail_exact(((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
        drop(im);
        small
    } else { im };
    Ok((im, w, h))
}

pub(crate) fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let t = head.trim_start_matches('\u{feff}').trim_start();
    t.starts_with("<svg") || ((t.starts_with("<?xml") || t.starts_with("<!--") || t.starts_with("<!DOCTYPE")) && head.contains("<svg"))
}

pub(crate) fn svg_pixels(bytes: &[u8], cap: u32) -> Option<(image::DynamicImage, u32, u32)> {
    use resvg::{tiny_skia, usvg};
    static FONTS: std::sync::OnceLock<Arc<usvg::fontdb::Database>> = std::sync::OnceLock::new();
    let mut o = usvg::Options { fontdb: FONTS.get_or_init(|| { let mut db = usvg::fontdb::Database::new(); db.load_system_fonts(); Arc::new(db) }).clone(), ..Default::default() };
    o.resources_dir = None;
    let tree = usvg::Tree::from_data(bytes, &o).ok()?;
    let size = tree.size();
    let (w, h) = (size.width().ceil().max(1.) as u32, size.height().ceil().max(1.) as u32);
    let limit = if cap > 0 { cap } else { 4096 };
    let k = (limit as f32 / w.max(h) as f32).min(1.);
    let mut pm = tiny_skia::Pixmap::new(((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(pm.width() as f32 / size.width(), pm.height() as f32 / size.height()), &mut pm.as_mut());
    let px: Vec<u8> = pm.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
    Some((image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(pm.width(), pm.height(), px)?), w, h))
}

fn decode_png(path: &Path, cap: u32) -> Option<(image::DynamicImage, u32, u32)> {
    let mut d = png::Decoder::new(std::io::BufReader::new(fdl_core::vfs::File::open(path).ok()?));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let info = r.info();
    let (w, h) = (info.width, info.height);
    if info.interlaced || w.max(h) <= cap { return None }
    let k = cap as f64 / w.max(h) as f64;
    let (tw, th) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    let n = match r.output_color_type() { (png::ColorType::Grayscale, _) => 1, (png::ColorType::GrayscaleAlpha, _) => 2, (png::ColorType::Rgb, _) => 3, (png::ColorType::Rgba, _) => 4, _ => return None };
    let col: Vec<u32> = (0..w).map(|x| (x as u64 * tw as u64 / w as u64) as u32).collect();
    let mut sum = vec![[0u64; 5]; tw as usize];
    let mut out = vec![0u8; tw as usize * th as usize * 4];
    let flush = |sum: &mut [[u64; 5]], row: &mut [u8]| {
        for (s, px) in sum.iter_mut().zip(row.as_chunks_mut::<4>().0) {
            for c in 0..3 { if let Some(v) = (s[c] + s[3] / 2).checked_div(s[3]) { px[c] = v as u8; } }
            if let Some(a) = (s[3] + s[4] / 2).checked_div(s[4]) { px[3] = a as u8; }
            *s = [0; 5];
        }
    };
    let mut oy = 0;
    for y in 0..h {
        let ty = (y as u64 * th as u64 / h as u64) as u32;
        if ty != oy { flush(&mut sum, &mut out[(oy * tw * 4) as usize..((oy + 1) * tw * 4) as usize]); oy = ty; }
        let row = r.next_row().ok()??;
        for (x, p) in row.data().chunks_exact(n).enumerate() {
            let (v, a) = match n { 1 => ([p[0]; 3], 255), 2 => ([p[0]; 3], p[1]), 3 => ([p[0], p[1], p[2]], 255), _ => ([p[0], p[1], p[2]], p[3]) };
            let s = &mut sum[col[x] as usize];
            let a = a as u64;
            for c in 0..3 { s[c] += v[c] as u64 * a; }
            s[3] += a;
            s[4] += 1;
        }
    }
    flush(&mut sum, &mut out[(oy * tw * 4) as usize..((oy + 1) * tw * 4) as usize]);
    Some((image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(tw, th, out)?), w, h))
}

fn decode_jpeg(bytes: &[u8], cap: u32) -> Option<(image::DynamicImage, u32, u32)> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let mut d = Decoder::new(bytes);
    d.read_info().ok()?;
    let info = d.info()?;
    let (w, h) = (info.width as u32, info.height as u32);
    if w.max(h) > cap {
        let k = cap as f64 * 0.85 / w.max(h) as f64;
        d.scale(((w as f64 * k).ceil() as u16).max(1), ((h as f64 * k).ceil() as u16).max(1)).ok()?;
    }
    let pixels = d.decode().ok()?;
    let out = d.info()?;
    let (ow, oh) = (out.width as u32, out.height as u32);
    let im = match out.pixel_format {
        PixelFormat::RGB24 => image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(ow, oh, pixels)?),
        PixelFormat::L8 => image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(ow, oh, pixels)?),
        _ => return None,
    };
    Some((im, w, h))
}

impl DocImages {
    fn sweep(&mut self, cx: &mut App) {
        let now = Instant::now();
        let live = cx.windows();
        let mut hollowed = 0;
        let gone: Vec<Arc<RenderImage>> = FRAMES.with(|f| {
            let mut f = f.borrow_mut();
            f.retain(|id, _| live.iter().any(|w| w.window_id() == *id));
            let mut map = self.0.borrow_mut();
            let mut cold = Vec::new();
            let mut on_screen = std::collections::HashSet::new();
            let mut bytes = 0usize;
            for (r, s) in map.iter_mut() {
                s.windows.retain(|id, _| f.contains_key(id));
                let shown = s.windows.iter().any(|(id, used)| f.get(id).is_some_and(|t| used >= t));
                if shown {
                    if let (Some(p), Some(Ok(_))) = (&s.path, &s.image) { on_screen.insert(p.clone()); }
                    if let (Some(Ok(im)), Some(ready)) = (&s.image, s.ready)
                        && !s.whole && !s.windows.is_empty() && s.windows.values().all(|used| *used > ready)
                        && let Some(h) = im.hollow() {
                        hollowed += 1;
                        s.image = Some(Ok(Arc::new(h)));
                    }
                    continue
                }
                let size = match &s.image {
                    Some(Ok(im)) => (0..im.frame_count().max(1)).map(|i| { let z = im.size(i); z.width.0.max(0) as usize * z.height.0.max(0) as usize * 4 }).sum(),
                    _ => 0,
                };
                bytes += size;
                cold.push((r.clone(), s.used, size, s.path.clone()));
            }
            cold.sort_by_key(|(_, used, _, _)| *used);
            let mut out = Vec::new();
            for (r, used, size, path) in cold {
                let superseded = path.is_some_and(|p| on_screen.contains(&p));
                if !superseded && now - used < UNUSED && bytes <= 64 * 1024 * 1024 { continue }
                bytes = bytes.saturating_sub(size);
                if let Some(Slot { image: Some(Ok(im)), .. }) = map.remove(&r) { out.push(im); }
            }
            out
        });
        if !gone.is_empty() || hollowed > 0 || DECODED.swap(false, std::sync::atomic::Ordering::Relaxed) { self.1 = 3; }
        for im in gone { cx.drop_image(im, None); }
        let old: Vec<Arc<RenderImage>> = {
            let mut t = TINY.lock().unwrap();
            let mut old = match t.as_mut().filter(|t| t.len() > TINY_MAX) {
                Some(t) => {
                    let mut by: Vec<(Arc<Path>, Instant)> = t.iter().map(|(p, e)| (p.clone(), e.2)).collect();
                    by.sort_by_key(|(_, u)| *u);
                    by.into_iter().take(TINY_MAX / 10).filter_map(|(p, _)| t.remove(&p).map(|e| e.0)).collect()
                }
                None => vec![],
            };
            for e in t.iter_mut().flat_map(|t| t.values_mut()).filter(|e| e.3 && now - e.2 > TINY_IN_ATLAS) { e.3 = false; old.push(e.0.clone()); }
            old
        };
        for im in old { cx.drop_image(im, None); }
        if self.1 > 0 { self.1 -= 1; release_freed(); }
    }

    fn remove(path: &Path, cx: &mut App) {
        let Some(e) = PICTURES.with(|p| p.get().cloned()) else { return };
        let map = e.read(cx).0.clone();
        let mut map = map.borrow_mut();
        let keys: Vec<Resource> = map.iter().filter(|(_, s)| s.path.as_deref() == Some(path)).map(|(r, _)| r.clone()).collect();
        for r in keys {
            if let Some(Slot { image: Some(Ok(im)), .. }) = map.remove(&r) { cx.defer(move |cx| cx.drop_image(im, None)); }
        }
    }

    fn stand_in(map: &mut HashMap<Resource, Slot>, path: &Option<Arc<Path>>, window: Option<(WindowId, Instant)>) -> Option<Decoded> {
        let path = path.as_ref()?;
        let s = map.values_mut().filter(|s| s.path.as_ref() == Some(path) && matches!(s.image, Some(Ok(_))))
            .max_by_key(|s| s.image.as_ref().and_then(|i| i.as_ref().ok()).map_or(0, |i| i.size(0).width.0))?;
        if let Some((id, t)) = window { s.used = t; s.windows.insert(id, t); }
        s.image.clone()
    }
}

fn release_freed() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" { fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize; }
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

fn key_of(r: &Resource) -> Option<(Arc<Path>, u32)> {
    let Resource::Uri(u) = r else { return None };
    KEYS.with(|k| k.borrow().get(u).cloned())
}

impl ImageCache for DocImages {
    fn peek(&self, r: &Resource) -> Option<Decoded> {
        let mut map = self.0.borrow_mut();
        if let Some(Some(d)) = map.get(r).map(|s| s.image.clone()) { return Some(d) }
        let path = map.get(r).map_or_else(|| key_of(r).map(|k| k.0), |s| s.path.clone());
        Self::stand_in(&mut map, &path, None)
    }
    fn load(&mut self, r: &Resource, window: &mut Window, cx: &mut App) -> Option<Decoded> {
        let id = window.window_handle().window_id();
        let now = Instant::now();
        let untracked = FRAMES.with(|f| !f.borrow().contains_key(&id));
        if let Some(s) = self.0.borrow_mut().get_mut(r) {
            s.used = now;
            s.windows.insert(id, s.used);
            s.whole |= untracked;
            s.wanted.store(ms(), Ordering::Relaxed);
            if s.image.is_some() { return s.image.clone() }
            if !s.waiters.contains(&window.current_view()) { s.waiters.push(window.current_view()); }
        } else {
            let key = key_of(r);
            let generation = Arc::new(());
            let wanted = Arc::new(AtomicU64::new(if untracked { u64::MAX } else { ms() }));
            self.keep_sweeping(cx);
            self.0.borrow_mut().insert(r.clone(), Slot { path: key.as_ref().map(|k| k.0.clone()), image: None, used: now, windows: HashMap::from([(id, now)]), generation: generation.clone(), waiters: vec![window.current_view()], ready: None, whole: untracked, wanted: wanted.clone() });
            let generation = Arc::downgrade(&generation);
            let gif = key.as_ref().is_some_and(|(p, _)| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")));
            let work: Work = match key {
                Some((p, c)) if !gif => Ok((p, c)),
                Some((p, _)) => Err(Box::pin(<ImgResourceLoader as Asset>::load(Resource::Path(p), cx))),
                None => Err(Box::pin(<ImgResourceLoader as Asset>::load(r.clone(), cx))),
            };
            let out = Arc::new(async_lock::OnceCell::new());
            QUEUE.lock().unwrap().push(Job { seq: SEQ.fetch_add(1, Ordering::Relaxed), work, slot: generation.clone(), wanted, window: id, out: out.clone() });
            cx.background_executor().spawn(run_next()).detach();
            let (map, r) = (self.0.clone(), r.clone());
            cx.spawn(async move |cx| {
                let d = out.wait().await.clone();
                let mut map = map.borrow_mut();
                if let Some(s) = map.get_mut(&r) && generation.ptr_eq(&Arc::downgrade(&s.generation)) {
                    match d {
                        Some(d) => {
                            s.image = Some(d);
                            s.ready = Some(Instant::now());
                            cx.update(|cx| { for view in s.waiters.drain(..) { cx.notify(view); } });
                        }
                        None => {
                            let waiters = map.remove(&r).map(|s| s.waiters).unwrap_or_default();
                            cx.update(|cx| { for view in waiters { cx.notify(view); } });
                        }
                    }
                }
                drop(map);
                release_freed();
            }).detach();
        }
        let mut map = self.0.borrow_mut();
        let path = map.get(r).and_then(|s| s.path.clone());
        Self::stand_in(&mut map, &path, Some((id, now)))
    }
}

impl ImageUi {
    pub fn new(window: AnyWindowHandle, cx: &mut App) -> Self {
        ImageUi {
            dims: RefCell::default(),
            boxes: Rc::default(),
            containers: RefCell::default(),
            hover: None,
            caption_focus: None,
            resize: None,
            crop: None,
            lightbox: None,
            press_open: None,
            lb_focus: cx.focus_handle(),
            chrome_task: None,
            window,
            remote: RefCell::default(),
            remote_dir: Store::assets_dir().join("remote"),
            generation: 0,
            retried: HashMap::new(),
            file_drop: None,
        }
    }

    fn remote_path(&self, url: &str) -> PathBuf {
        self.remote_dir.join(remote_name(url))
    }

    fn resolve(&self, src: &str) -> Src {
        if src.starts_with("http://") || src.starts_with("https://") {
            if self.remote.borrow().get(src) == Some(&Remote::Failed) {
                return Src::Failed;
            }
            let p = self.remote_path(src);
            if self.dims.borrow().contains_key(&p) || p.fs_exists() {
                return Src::Local(p);
            }
            if !crate::settings::prefs().remote_images && !self.retried.contains_key(src) {
                return Src::Blocked;
            }
            self.remote.borrow_mut().entry(src.to_string()).or_insert(Remote::Queued);
            return Src::Pending;
        }
        match image_path(src) {
            Some(p) if self.dims.borrow().contains_key(&p) || p.fs_exists() => Src::Local(p),
            Some(_) => Src::Missing,
            None => Src::Failed,
        }
    }

    pub(super) fn dims(&self, p: &Path) -> Option<(f32, f32)> {
        if let Some(d) = self.dims.borrow().get(p) {
            return *d;
        }
        let d = shown_dims(p).map(|(w, h)| (w as f32, h as f32));
        self.dims.borrow_mut().insert(p.to_path_buf(), d);
        d
    }

    fn local(&self, src: &str) -> Option<PathBuf> {
        match self.resolve(src) {
            Src::Local(p) => Some(p),
            _ => None,
        }
    }

    fn on_disk(&self, src: &str) -> Option<(PathBuf, bool)> {
        if src.starts_with("http://") || src.starts_with("https://") { return None }
        match self.resolve(src) {
            Src::Local(p) => Some((p, true)),
            Src::Missing => image_path(src).map(|p| (p, false)),
            _ => None,
        }
    }
}

fn cut_middle(s: &str, keep: usize) -> String {
    let n = s.chars().count();
    if n <= keep { return s.to_string() }
    let tail = keep / 2;
    let head = keep - tail;
    let mut out: String = s.chars().take(head).collect();
    out.push('…');
    out.extend(s.chars().skip(n - tail));
    out
}

fn nearest_dir(p: &Path) -> Option<PathBuf> {
    p.ancestors().skip(1).find(|d| !d.as_os_str().is_empty() && d.fs_is_dir()).map(Path::to_path_buf)
}

#[derive(Clone, Copy)]
pub(super) struct Geo {
    pub w: f32,
    pub h: f32,
    pub fw: f32,
    pub fh: f32,
    pub crop: [f32; 4],
}

fn valid_crop(c: Option<[f32; 4]>) -> Option<[f32; 4]> {
    c.filter(|c| c.iter().all(|v| (0. ..=1.).contains(v)) && c[0] < c[2] && c[1] < c[3] && *c != FULL)
}

fn geometry(width: Option<f32>, height: Option<f32>, crop: Option<[f32; 4]>, share: Option<f32>, in_row: bool, natural: Option<(f32, f32)>, container: f32) -> Geo {
    let c = valid_crop(crop).unwrap_or(FULL);
    let (frw, frh) = (c[2] - c[0], c[3] - c[1]);
    let (w, h) = match (width, height, natural) {
        (Some(w), Some(h), _) if w > 0. && h > 0. => (w, h),
        (Some(w), _, Some((nw, nh))) if w > 0. && nw > 0. => (w, w * (nh * frh) / (nw * frw)),
        (_, _, Some((nw, nh))) if nw > 0. && nh > 0. => (nw * frw, nh * frh),
        _ => FALLBACK,
    };
    let share = share.map(|s| if !in_row && s > 0. && s < 1. && container > 0. { (super::grid::column_span(s, container) / container).max(s * 0.5) } else { s });
    let dw = fdl_core::picture::shown_width(Some(w), share, None, container, in_row).unwrap_or(w);
    let dh = h * dw / w;
    Geo { w: dw, h: dh, fw: dw / frw, fh: dh / frh, crop: c }
}

fn fit_scale(w: f32, h: f32, vw: f32, vh: f32) -> f32 {
    if h / w > 2.4 && h >= vh && w > 400. { return (520f32).min(0.95 * vw) / w }
    let cap: f32 = if w < 400. || h < 400. { 2.55 } else if w < 800. || h < 800. { 2. } else { 1. };
    cap.min(0.95 * vw / w).min(0.9 * vh / h)
}

fn crop_display(g: &Geo, container: f32) -> (f32, f32) {
    let s = (container.max(MIN) / g.fw).min(1.);
    (g.fw * s, g.fh * s)
}

pub(super) fn spinning(id: &'static str, size: f32, color: Hsla, period: f32) -> AnyElement {
    svg()
        .path("editor-icons/spinner.svg")
        .size(px(size))
        .flex_none()
        .text_color(color)
        .with_animation(id, Animation::new(Duration::from_secs_f32(period)).repeat(), |s, t| {
            s.with_transformation(Transformation::rotate(percentage(t)))
        })
        .into_any_element()
}

fn loading_el() -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(spinning("img-loading", 50., theme::c(craft::N400), 2.))
        .into_any_element()
}

fn error_el(w: f32, h: f32, missing: Option<&Path>, blocked: bool, border: Hsla, retry: Option<Rc<dyn Fn(&mut App)>>) -> AnyElement {
    let text = |s: &'static str| div().text_size(px(13.)).line_height(px(24.)).my(px(4.)).child(s);
    let link = |s: &'static str| {
        let r = retry.clone();
        div()
            .id("img-retry")
            .text_color(Theme::link())
            .cursor_control()
            .child(s)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                if let Some(r) = &r {
                    r(cx);
                }
            })
    };
    let path = missing.filter(|_| w > 120. && h > 96.).map(|p| {
        div().text_size(px(12.)).line_height(px(16.)).whitespace_nowrap().child(cut_middle(&crate::copy_path::shown(p), ((w - 30.) / 7.) as usize))
    });
    let body = if missing.is_some() {
        (w > 58. && h > 58.).then(|| text(crate::settings::text("文件不存在")).into_any_element())
    } else if blocked && w > 220. && h > 58. {
        Some(text("").flex().child(crate::settings::tr("未自动下载网络图片，", "Web image not downloaded. ")).child(link(crate::settings::tr("点击加载", "Load"))).into_any_element())
    } else if w > 162. && h > 58. {
        Some(text("").flex().child(crate::settings::text("加载失败，")).child(link(crate::settings::text("点击重试"))).into_any_element())
    } else if w > 58. && h > 58. {
        Some(text("").child(link(crate::settings::text("点击重试"))).into_any_element())
    } else {
        None
    };
    div()
        .absolute()
        .inset_0()
        .rounded(px(RADIUS))
        .border_1()
        .border_color(border)
        .bg(Theme::bg_overlay())
        .px(px(15.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .text_color(Theme::text_caption())
        .font_family(theme::DOC_UI_FONT)
        .when(w > 120. && h > 162., |d| d.child(icon("image-broken", 56., Theme::icon()).mb(px(8.))))
        .children(body)
        .children(path)
        .into_any_element()
}

impl R<'_> {
    pub(super) fn image(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let BlockKind::Image { src, width, height, caption, crop, share, .. } = &b.kind else { return div().into_any_element() };
        let ed = self.ed;
        let ui = &ed.img;
        let id = b.id;
        let container = if env.width > 0. { env.width } else { ed.content_width() };
        if !self.ghost {
            ui.containers.borrow_mut().insert(id, container);
        }
        let source = ui.resolve(src);
        let natural = match &source {
            Src::Local(p) => ui.dims(p),
            _ => None,
        };
        let g = geometry(*width, *height, *crop, *share, env.row, natural, container);
        let cropping = !self.ghost && ui.crop.as_ref().is_some_and(|c| c.id == id);
        let (bw, bh) = if cropping { crop_display(&g, container) } else { (g.w, g.h) };
        let active = !self.ghost && ed.image_active(id, self.focused);
        let hovered = !self.ghost && ui.hover == Some(id);
        let show_caption = caption.as_ref().is_some_and(|c| !c.is_empty() || (active && !ed.read_only));
        let ok = matches!(source, Src::Local(_));
        let ring = if active {
            Theme::primary()
        } else if hovered {
            theme::ca(craft::N1000, 0.16)
        } else {
            Theme::line_border()
        };
        let radius = if cropping || g.crop != FULL { 0. } else { RADIUS };

        let weak = cx.weak_entity();
        let src_s = src.clone();
        let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx: &mut App| {
            let _ = weak.update(cx, |e, cx| e.retry_image(&src_s, cx));
        });
        let content = match source {
            Src::Local(p) => {
                let (iw, ih, ix, iy) = if g.crop != FULL && !cropping {
                    (g.fw, g.fh, -g.crop[0] * g.fw, -g.crop[1] * g.fh)
                } else {
                    (bw, bh, 0., 0.)
                };
                let r = retry.clone();
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(
                        picture(&p, iw.max(ih))
                            .absolute()
                            .left(px(ix))
                            .top(px(iy))
                            .w(px(iw))
                            .h(px(ih))
                            .rounded(px(radius))
                            .object_fit(ObjectFit::Fill)
                            .with_loading(loading_el)
                            .with_fallback(move || error_el(bw, bh, None, false, ring, Some(r.clone())))
                            .id(("img", id.0)),
                    )
                    .into_any_element()
            }
            Src::Pending => loading_el(),
            Src::Missing => error_el(bw, bh, image_path(src).as_deref(), false, ring, None),
            Src::Failed => error_el(bw, bh, None, false, ring, Some(retry)),
            Src::Blocked => error_el(bw, bh, None, true, ring, Some(retry)),
        };
        let outline = (ok && !cropping && (active || hovered)).then(|| {
            let d = div().absolute().inset_0().rounded(px(radius));
            if active { d.border_2().border_color(Theme::primary()) } else { d.border_1().border_color(ring) }
        });
        let handles = (ok && !self.ghost && !cropping && !ed.read_only && !env.row && (active || hovered)).then(|| {
            [(true, true), (false, true), (true, false), (false, false)].map(|(left, top)| {
                let cursor = if left == top { CursorStyle::ResizeUpLeftDownRight } else { CursorStyle::ResizeUpRightDownLeft };
                div()
                    .id(("img-handle", id.0 * 4 + left as u64 * 2 + top as u64))
                    .absolute()
                    .size(px(20.))
                    .map(|d| if left { d.left(px(-9.)) } else { d.right(px(-9.)) })
                    .map(|d| if top { d.top(px(-9.)) } else { d.bottom(px(-9.)) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(cursor)
                    .child(
                        div()
                            .size(px(10.))
                            .rounded_full()
                            .bg(gpui::white())
                            .border_1()
                            .border_color(if active { Theme::primary() } else { theme::ca(craft::N1000, 0.24) })
                            .shadow(vec![BoxShadow { color: Theme::shadow(), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false }]),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            e.start_resize(id, left, cursor, ev.position.x, window, cx);
                        }),
                    )
            })
        });
        let overlay = cropping.then(|| ui.crop.as_ref().map(|c| self.crop_overlay(c, bw, bh, cx))).flatten();
        let row_actions = (env.row
            && !self.ghost
            && !cropping
            && !active
            && hovered
            && ed.block_drag.is_none()
            && ed.col_drag.is_none())
        .then(|| {
            let white = gpui::white();
            let act_btn = |key: &'static str, ic: &'static str, tip: &'static str, f: fn(&mut Editor, BlockId, &mut Window, &mut Context<Editor>)| {
                div()
                    .id((key, id.0))
                    .size(px(24.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_control()
                    .hover(|s| s.bg(theme::rgbaf(255, 255, 255, 0.18)))
                    .tip_above(tip, None)
                    .child(icon(ic, 14., white))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            f(e, id, window, cx);
                        }),
                    )
            };
            let mut pill = div()
                .id(("img-row-actions", id.0))
                .absolute()
                .top(px(6.))
                .right(px(6.))
                .px(px(3.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(theme::rgbaf(0x14, 0x15, 0x17, 0.72))
                .border_1()
                .border_color(theme::rgbaf(255, 255, 255, 0.14))
                .flex()
                .items_center()
                .gap(px(2.))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                })
                .child(act_btn("ir-zoom", "maximize", pick("Zoom Image", "查看大图"), |e, id, window, cx| {
                    e.open_lightbox(id, window, cx);
                }));
            if can_annotate_src(ui, src, ed.read_only) {
                pill = pill.child(act_btn("ir-annotate", "pen-line", pick("Annotate Image", "批注图片"), |e, id, window, cx| {
                    e.open_lightbox_annotate(id, window, cx);
                }));
            }
            if !ed.read_only {
                pill = pill
                    .child(act_btn("ir-detach", "unlink", pick("Detach to Standalone Image", "拆分为独立图片"), |e, id, window, cx| {
                        e.detach_image_from_row(id, window, cx);
                    }))
                    .child(act_btn("ir-delete", "trash-2", pick("Delete Image", "删除图片"), |e, id, window, cx| {
                        e.delete_image_block(id, window, cx);
                    }));
            }
            pill
        });
        let boxes = ui.boxes.clone();
        let recorder = (!self.ghost).then(|| {
            canvas(move |bounds, _, _| { boxes.borrow_mut().insert(id, bounds); }, |_, _, _, _| {})
                .absolute()
                .inset_0()
        });
        let image_box = div()
            .id(("image-box", id.0))
            .relative()
            .flex_none()
            .w(px(bw))
            .h(px(bh))
            .cursor(CursorStyle::Arrow)
            .child(content)
            .children(outline)
            .when_some(handles, |d, hs| d.children(hs))
            .children(overlay)
            .children(recorder)
            .children(row_actions)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    e.img.press_open = None;
                    let can_open = e.img.lightbox.is_none() && !ev.modifiers.shift && e.img.crop.is_none();
                    let active = e.image_active(id, e.focus.is_focused(window));
                    let draggable = !ev.modifiers.platform && !e.read_only;
                    if can_open && ev.click_count == 2 && active {
                        cx.stop_propagation();
                        window.prevent_default();
                        e.open_lightbox(id, window, cx);
                    } else if can_open && ev.click_count == 1 && active {
                        cx.stop_propagation();
                        window.prevent_default();
                        e.img.press_open = Some(id);
                        if draggable { e.press_handle(id, ev.position); }
                        cx.notify();
                    } else if ev.click_count == 1 && !ev.modifiers.shift && e.img.crop.is_none() && draggable {
                        e.press_handle(id, ev.position);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |e, _: &MouseUpEvent, window, cx| {
                    let dragged = e.block_drag.as_ref().is_some_and(|d| d.started);
                    if e.img.press_open.take() == Some(id) && !dragged && e.img.lightbox.is_none() {
                        e.open_lightbox(id, window, cx);
                    }
                }),
            );
        let caption_el = show_caption.then(|| {
            let wrap = div().id(("image-caption", id.0)).mt(px(6.)).w_full().flex().font_family(theme::DOC_UI_FONT);
            if self.ghost {
                return wrap
                    .justify_center()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::LIGHT)
                    .text_color(Theme::caption())
                    .child(caption.clone().unwrap_or_default())
                    .into_any_element();
            }
            wrap
                .child(ed.caption_view(id, super::caption::CaptionKind::Image, bw, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        cx.notify();
                    }),
                )
                .into_any_element()
        });
        div()
            .w_full()
            .flex()
            .map(|d| match b.align {
                Align::Left | Align::Justify => d.justify_start(),
                Align::Center => d.justify_center(),
                Align::Right => d.justify_end(),
            })
            .when(show_caption, |d| d.pb(px(4.)))
            .child(div().flex().flex_col().w(px(bw)).child(image_box).children(caption_el))
            .into_any_element()
    }

    fn crop_overlay(&self, c: &CropEdit, fw: f32, fh: f32, cx: &mut Context<Editor>) -> AnyElement {
        let id = c.id;
        let [l, t, r, b] = c.rect;
        let (x, y, w, h) = (l * fw, t * fh, (r - l) * fw, (b - t) * fh);
        let mask = |n: u64, x: f32, y: f32, w: f32, h: f32| {
            div()
                .id(("crop-mask", n))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(0.)))
                .h(px(h.max(0.)))
                .bg(theme::rgbaf(0, 0, 0, 0.3))
                .cursor(CursorStyle::Arrow)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                })
        };
        let k = |d: f32| ((d - 4.) / 2.).min(24.);
        let v = |d: f32| (d - 52.).min(24.);
        let (kw, kh) = (k(w), k(h));
        let mut bars: Vec<(f32, f32, f32, f32)> = vec![
            (-1., -1., kw, 6.),
            (-1., -1., 6., kh),
            (w + 1. - kw, -1., kw, 6.),
            (w + 1. - 6., -1., 6., kh),
            (-1., h + 1. - 6., kw, 6.),
            (-1., h + 1. - kh, 6., kh),
            (w + 1. - kw, h + 1. - 6., kw, 6.),
            (w + 1. - 6., h + 1. - kh, 6., kh),
        ];
        if w > 52. {
            let vw = v(w);
            bars.push(((w - vw) / 2., -1., vw, 6.));
            bars.push(((w - vw) / 2., h + 1. - 6., vw, 6.));
        }
        if h > 52. {
            let vh = v(h);
            bars.push((-1., (h - vh) / 2., 6., vh));
            bars.push((w + 1. - 6., (h - vh) / 2., 6., vh));
        }
        let bar = |(x, y, w, h): (f32, f32, f32, f32), inset: f32, color: Hsla| {
            div().absolute().left(px(x + inset)).top(px(y + inset)).w(px((w - 2. * inset).max(0.))).h(px((h - 2. * inset).max(0.))).bg(color)
        };
        let grab = |n: u64, hx: i8, hy: i8, moving: bool, cursor: CursorStyle| {
            div().id(("crop-grab", id.0 * 16 + n)).absolute().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    if moving && ev.click_count == 2 {
                        return e.save_crop(true, window, cx);
                    }
                    e.start_crop_drag(hx, hy, moving, cursor, ev.position, cx);
                }),
            )
        };
        let corner = |hx: i8, hy: i8| if hx == hy { CursorStyle::ResizeUpLeftDownRight } else { CursorStyle::ResizeUpRightDownLeft };
        let mut area = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .child(div().absolute().inset_0().border_1().border_dashed().border_color(theme::rgbaf(255, 255, 255, 0.8)))
            .child(grab(0, 0, 0, true, CursorStyle::OpenHand).inset_0());
        for bb in &bars {
            area = area.child(bar(*bb, 0., gpui::white()));
        }
        for bb in &bars {
            area = area.child(bar(*bb, 1., theme::c(craft::N800)));
        }
        let s = 24.;
        area = area
            .child(grab(1, -1, -1, false, corner(-1, -1)).left_0().top_0().size(px(s)))
            .child(grab(2, 1, -1, false, corner(1, -1)).right_0().top_0().size(px(s)))
            .child(grab(3, -1, 1, false, corner(-1, 1)).left_0().bottom_0().size(px(s)))
            .child(grab(4, 1, 1, false, corner(1, 1)).right_0().bottom_0().size(px(s)))
            .child(grab(5, -1, 0, false, CursorStyle::ResizeLeftRight).left_0().top(px(h / 2. - 12.)).size(px(s)))
            .child(grab(6, 1, 0, false, CursorStyle::ResizeLeftRight).right_0().top(px(h / 2. - 12.)).size(px(s)))
            .child(grab(7, 0, -1, false, CursorStyle::ResizeUpDown).top_0().left(px(w / 2. - 12.)).size(px(s)))
            .child(grab(8, 0, 1, false, CursorStyle::ResizeUpDown).bottom_0().left(px(w / 2. - 12.)).size(px(s)))
            .child(grab(9, 0, 0, true, CursorStyle::OpenHand).left(px(12.)).top(px(12.)).w(px((w - 24.).max(0.))).h(px((h - 24.).max(0.))));
        div()
            .absolute()
            .inset_0()
            .child(mask(id.0 * 4, 0., 0., fw, y))
            .child(mask(id.0 * 4 + 1, 0., y + h, fw, fh - y - h))
            .child(mask(id.0 * 4 + 2, 0., y, x, h))
            .child(mask(id.0 * 4 + 3, x + w, y, fw - x - w, h))
            .child(area)
            .into_any_element()
    }
}

impl Editor {
    pub(super) fn active_image(&self, focused: bool) -> Option<BlockId> {
        if let Some(id) = self.img.caption_focus {
            return Some(id);
        }
        let h = self.core.sel.head.block;
        (focused
            && !self.core.in_block_mode()
            && self.core.cell_sel.is_none()
            && self.core.sel.is_collapsed()
            && matches!(self.core.kind_of(h), Some(BlockKind::Image { .. })))
        .then_some(h)
    }

    pub(super) fn image_active(&self, id: BlockId, focused: bool) -> bool {
        self.active_image(focused) == Some(id)
    }

    fn image_geo(&self, id: BlockId) -> Option<(Geo, f32)> {
        let BlockKind::Image { src, width, height, crop, share, .. } = self.core.kind_of(id)? else { return None };
        let container = self.img.containers.borrow().get(&id).copied().unwrap_or(self.content_width());
        let natural = self.img.local(src).and_then(|p| self.img.dims(&p));
        Some((geometry(*width, *height, *crop, *share, self.core.in_picture_row(id), natural, container), container))
    }

    pub(super) fn image_nonces(&self, focused: bool) -> Vec<(BlockId, u64)> {
        let mut out = vec![];
        if let Some(id) = self.active_image(focused)
            && matches!(self.core.kind_of(id), Some(BlockKind::Image { caption: Some(c), .. }) if c.is_empty())
        {
            out.push((id, 0x5bd1_e995_u64.wrapping_mul(id.0 | 1)));
        }
        if let Some(c) = &self.img.crop {
            out.push((c.id, 0x9e37_79b9_u64.wrapping_mul(c.id.0 | 1) ^ 0xc0ff_ee));
        }
        out
    }

    pub(super) fn image_hover(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let prev = self.img.hover;
        let hit = self
            .img
            .boxes
            .borrow()
            .iter()
            .find(|(id, b)| b.contains(&p) || (prev == Some(**id) && b.dilate(px(9.)).contains(&p)))
            .map(|(id, _)| *id);
        if hit != prev {
            self.img.hover = hit;
            cx.notify();
        }
    }

    fn retry_image(&mut self, src: &str, cx: &mut Context<Self>) {
        if self.img.retried.get(src).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.img.retried.insert(src.to_string(), Instant::now());
        self.img.remote.borrow_mut().remove(src);
        let p = if src.starts_with("http://") || src.starts_with("https://") { Some(self.img.remote_path(src)) } else { image_path(src) };
        if let Some(p) = p {
            self.img.dims.borrow_mut().remove(&p);
            DocImages::remove(&p, cx);
        }
        self.img.generation += 1;
        cx.notify();
    }

    fn start_resize(&mut self, id: BlockId, left: bool, cursor: CursorStyle, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some((g, container)) = self.image_geo(id) else { return };
        let center = self.core.block(id).is_some_and(|b| b.align == Align::Center);
        window.focus(&self.focus, cx);
        self.menu = None;
        self.slash = None;
        self.core.clear_block_sel();
        self.core.cell_sel = None;
        self.core.sel = Selection::caret(Pos::new(id, 0));
        self.img.resize = Some(Resize {
            id,
            from_x: x,
            start_w: g.w,
            dir: if left { -1. } else { 1. },
            mul: if center { 2. } else { 1. },
            max: container.max(MIN),
            aspect: g.h / g.w,
            changed: false,
            cursor,
        });
        cx.notify();
    }

    pub(super) fn resizing_image(&self) -> bool {
        self.img.resize.is_some()
    }

    pub(super) fn resize_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(r) = &self.img.resize else { return };
        let dx = f32::from(x - r.from_x).round();
        let w = clampf(r.start_w + dx * r.dir * r.mul, MIN, r.max);
        let (id, h) = (r.id, w * r.aspect);
        let same = matches!(self.core.kind_of(id), Some(BlockKind::Image { width: Some(cw), .. }) if (*cw - w).abs() < 0.01);
        if same || (!r.changed && (w - r.start_w).abs() < 0.01) {
            return;
        }
        if !r.changed {
            self.core.checkpoint(EditKind::Other);
        }
        if let Some(r) = &mut self.img.resize {
            r.changed = true;
        }
        if let Some(BlockKind::Image { width, height, share, .. }) = self.core.block_mut(id).map(|b| &mut b.kind) {
            *width = Some(w);
            *height = Some(h);
            *share = None;
        }
        cx.notify();
    }

    pub(super) fn set_image_fraction(&mut self, id: BlockId, frac: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((g, container)) = self.image_geo(id) else { return };
        let w = clampf(super::grid::column_span(frac, container).round(), MIN, container.max(MIN));
        let kept = matches!(self.core.kind_of(id), Some(BlockKind::Image { share: Some(s), .. }) if (s - frac).abs() < 1e-4);
        if kept || g.w <= 0. { return }
        let h = w * g.h / g.w;
        self.core.checkpoint(EditKind::Other);
        if let Some(BlockKind::Image { width, height, share, .. }) = self.core.block_mut(id).map(|b| &mut b.kind) {
            *width = Some(w);
            *height = Some(h);
            *share = Some(frac);
        }
        self.changed_preserving_viewport(window, cx);
    }

    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.img.resize.take() {
            if r.changed {
                self.core.dirty = false;
                cx.emit(EditorEvent::Changed);
            }
            cx.notify();
        }
    }

    pub(super) fn cropping(&self) -> bool {
        self.img.crop.is_some()
    }

    fn start_crop(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if self.img.crop.as_ref().is_some_and(|c| c.id != id) {
            self.save_crop(false, window, cx);
        }
        let Some((g, _)) = self.image_geo(id) else { return };
        if g.w < MIN || g.h < MIN {
            return;
        }
        self.img.crop = Some(CropEdit { id, rect: g.crop, drag: None });
        cx.notify();
    }

    pub(super) fn save_crop(&mut self, reselect: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.img.crop.take() else { return };
        let round = |v: f32| (v * 10000.).round() / 10000.;
        let rect = c.rect.map(|v| clampf(round(v), 0., 1.));
        let new = valid_crop(Some(rect));
        if let Some((g, container)) = self.image_geo(c.id)
            && new.unwrap_or(FULL) != g.crop
        {
            let (fw, fh) = crop_display(&g, container);
            let r = new.unwrap_or(FULL);
            self.core.checkpoint(EditKind::Other);
            if let Some(BlockKind::Image { width, height, crop, .. }) = self.core.block_mut(c.id).map(|b| &mut b.kind) {
                *crop = new;
                *width = Some(fw * (r[2] - r[0]));
                *height = Some(fh * (r[3] - r[1]));
            }
            self.core.dirty = false;
            cx.emit(EditorEvent::Changed);
        }
        if reselect {
            window.focus(&self.focus, cx);
            self.core.clear_block_sel();
            self.core.cell_sel = None;
            self.core.sel = Selection::caret(Pos::new(c.id, 0));
        }
        cx.notify();
    }

    pub(super) fn cancel_crop(&mut self, cx: &mut Context<Self>) {
        if self.img.crop.take().is_some() {
            cx.notify();
        }
    }

    fn reset_crop(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.img.crop = None;
        let Some(BlockKind::Image { crop, .. }) = self.core.kind_of(id) else { return };
        let Some(c) = valid_crop(*crop) else { return cx.notify() };
        self.core.checkpoint(EditKind::Other);
        if let Some(BlockKind::Image { width, height, crop, .. }) = self.core.block_mut(id).map(|b| &mut b.kind) {
            *crop = None;
            *width = width.map(|w| w / (c[2] - c[0]));
            *height = height.map(|h| h / (c[3] - c[1]));
        }
        self.core.dirty = false;
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    pub(super) fn sync_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = &self.img.crop else { return };
        let id = c.id;
        if !matches!(self.core.kind_of(id), Some(BlockKind::Image { .. })) {
            self.img.crop = None;
            return;
        }
        if c.drag.is_some() {
            return;
        }
        let caret = !self.core.in_block_mode() && self.core.sel.is_collapsed() && self.core.sel.head.block == id;
        let owner = caret || self.core.block_sel_ids() == [id] || self.img.caption_focus == Some(id);
        if !owner {
            self.save_crop(false, window, cx);
        }
    }

    fn start_crop_drag(&mut self, hx: i8, hy: i8, moving: bool, cursor: CursorStyle, from: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(id) = self.img.crop.as_ref().map(|c| c.id) else { return };
        let Some((g, container)) = self.image_geo(id) else { return };
        let (fw, fh) = crop_display(&g, container);
        let Some(c) = &mut self.img.crop else { return };
        let [l, t, r, b] = c.rect;
        c.drag = Some(CropDrag {
            hx,
            hy,
            moving,
            from,
            start: [l * fw, t * fh, (r - l) * fw, (b - t) * fh],
            size: (fw, fh),
            cursor: if moving { CursorStyle::ClosedHand } else { cursor },
        });
        cx.notify();
    }

    pub(super) fn crop_dragging(&self) -> bool {
        self.img.crop.as_ref().is_some_and(|c| c.drag.is_some())
    }

    pub(super) fn crop_drag_to(&mut self, p: Point<Pixels>, shift: bool, cx: &mut Context<Self>) {
        let Some(c) = &mut self.img.crop else { return };
        let Some(d) = &c.drag else { return };
        let (dx, dy) = (f32::from(p.x - d.from.x), f32::from(p.y - d.from.y));
        let (fw, fh) = d.size;
        let [x, y, w, h] = d.start;
        let next = if d.moving {
            Some([clampf(x + dx, 0., fw - w), clampf(y + dy, 0., fh - h), w, h])
        } else {
            let axis = |e: i8, x: f32, w: f32, dx: f32, max: f32| match e {
                -1 => {
                    let nx = clampf(x + dx, 0., x + w - MIN);
                    (nx, x + w - nx)
                }
                1 => (x, clampf(w + dx, MIN, max - x)),
                _ => (x, w),
            };
            let (nx, nw) = axis(d.hx, x, w, dx, fw);
            let (ny, nh) = axis(d.hy, y, h, dy, fh);
            if !shift {
                Some([nx, ny, nw, nh])
            } else {
                let a = w / h;
                let r = match (d.hx, d.hy) {
                    (_, 0) => [nx, y + (h - nw / a) / 2., nw, nw / a],
                    (0, _) => [x + (w - nh * a) / 2., ny, nh * a, nh],
                    (_, hy) if w <= h => {
                        let nh = nw / a;
                        [nx, if hy < 0 { y + h - nh } else { y }, nw, nh]
                    }
                    (hx, _) => {
                        let nw = nh * a;
                        [if hx < 0 { x + w - nw } else { x }, ny, nw, nh]
                    }
                };
                let ok = r[2] >= MIN - 0.01 && r[3] >= MIN - 0.01 && r[0] >= -0.01 && r[1] >= -0.01 && r[0] + r[2] <= fw + 0.01 && r[1] + r[3] <= fh + 0.01;
                ok.then_some(r)
            }
        };
        let Some([nx, ny, nw, nh]) = next else { return };
        let rect = [nx / fw, ny / fh, (nx + nw) / fw, (ny + nh) / fh].map(|v| clampf(v, 0., 1.));
        if rect != c.rect {
            c.rect = rect;
            cx.notify();
        }
    }

    pub(super) fn end_crop_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.img.crop
            && c.drag.take().is_some()
        {
            cx.notify();
        }
    }

    pub(super) fn image_drag_layer(&self) -> Option<AnyElement> {
        let cursor = match (&self.img.resize, &self.img.crop) {
            (Some(r), _) => r.cursor,
            (_, Some(CropEdit { drag: Some(d), .. })) => d.cursor,
            _ => return None,
        };
        Some(div().id("image-drag-layer").absolute().inset_0().occlude().cursor(cursor).into_any_element())
    }

    pub(super) fn image_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focused = self.focus.is_focused(window);
        let id = match &self.img.crop {
            Some(c) => c.id,
            None => self.active_image(focused)?,
        };
        if self.menu.is_some()
            || self.slash.is_some()
            || self.img.resize.is_some()
            || self.img.lightbox.is_some()
            || self.dragging
            || self.block_drag.is_some()
            || self.crop_dragging()
        {
            return None;
        }
        let rect = self.probed(Probe::Image(id))?;
        let viewport = self.list.viewport_bounds();
        if !rect.intersects(&viewport) {
            return None;
        }
        let b = self.core.block(id)?;
        let BlockKind::Image { src, caption, crop, .. } = &b.kind else { return None };
        let ok = self.img.local(src).is_some();
        let cropping = self.img.crop.as_ref().is_some_and(|c| c.id == id);
        let reset = match &self.img.crop {
            Some(c) if cropping => c.rect != FULL,
            _ => valid_crop(*crop).is_some(),
        };
        let small = !cropping && self.image_geo(id).is_some_and(|(g, _)| g.w.round() < MIN || g.h.round() < MIN);
        let has_caption = caption.as_ref().is_some_and(|c| !c.is_empty());
        let align = b.align;

        let btn = |id: &'static str, ic: &'static str| Button::ghost(id).sized(ButtonSize::Sm).editor_icon(ic);
        let sep = ButtonGroupSeparator::new;
        let act = |f: fn(&mut Editor, BlockId, &mut Window, &mut Context<Editor>)| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                f(e, id, window, cx);
            })
        };
        let mut bar = Toolbar::new("image-toolbar").on_mouse_down(MouseButton::Left, |_, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
        });
        let mut widths = vec![];
        if ok {
            let crop_btn = if small {
                Toggle::new("itb-crop")
                    .editor_icon("crop")
                    .disabled(true)
                    .tip_above(crate::settings::text("图片过小，请放大后重试"), None)
            } else {
                Toggle::new("itb-crop")
                    .editor_icon("crop")
                    .pressed(cropping)
                    .tip_above(if cropping { crate::settings::text("保存裁剪") } else { crate::settings::text("裁剪") }, None)
                    .on_mouse_down(
                        MouseButton::Left,
                        act(|e, id, window, cx| {
                            if e.img.crop.as_ref().is_some_and(|c| c.id == id) {
                                e.save_crop(true, window, cx);
                            } else {
                                e.start_crop(id, window, cx);
                            }
                        }),
                    )
            };
            bar = bar.child(crop_btn);
            widths.push(tw::TOGGLE);
            if reset {
                bar = bar.child(
                    btn("itb-reset", "image-reset")
                        .tip_above(crate::settings::text("重置图片"), None)
                        .on_mouse_down(MouseButton::Left, act(|e, id, _, cx| e.reset_crop(id, cx))),
                );
                widths.push(tw::BUTTON);
            }
            bar = bar.child(sep());
            widths.push(tw::SEPARATOR);
        }
        bar = bar.child(
            btn("itb-caption", "caption")
                .tip_above(if has_caption { crate::settings::text("编辑描述") } else { crate::settings::text("添加描述") }, None)
                .on_mouse_down(MouseButton::Left, act(|e, id, window, cx| e.edit_caption(id, window, cx))),
        );
        widths.push(tw::BUTTON);
        let row = self.core.in_picture_row(id);
        if !row {
            bar = bar.child(sep());
            widths.push(tw::SEPARATOR);
        }
        let sides = [
            ("itb-left", "align-left", crate::settings::text("左对齐"), Align::Left),
            ("itb-center", "align-center", crate::settings::text("居中对齐"), Align::Center),
            ("itb-right", "align-right", crate::settings::text("右对齐"), Align::Right),
        ];
        let tight = !row && !cropping && f32::from(viewport.size.width) < 480.;
        if tight {
            let at = sides.iter().position(|s| s.3 == align).unwrap_or(1);
            let (_, ic, tip, _) = sides[at];
            let next = sides[(at + 1) % 3].3;
            bar = bar.child(
                Toggle::new("itb-side").editor_icon(ic).tip_above(tip, None).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        e.core.set_align(&[id], next);
                        e.changed_preserving_viewport(window, cx);
                    }),
                ),
            );
            widths.push(tw::TOGGLE);
        }
        for (key, ic, tip, a) in sides.into_iter().filter(|_| !row && !tight) {
            let on = align == a;
            bar = bar.child(
                Toggle::new(key)
                    .editor_icon(ic)
                    .pressed(on)
                    .tip_above(tip, None)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            e.core.set_align(&[id], a);
                            e.changed_preserving_viewport(window, cx);
                        }),
                    ),
            );
            widths.push(tw::TOGGLE);
        }
        if !cropping && ok && !row {
            let now = self.image_geo(id).map(|(g, c)| g.w / c.max(1.));
            let g = crate::design::geo();
            let mut style = window.text_style();
            style.font_family = crate::theme::ui_family().into();
            bar = bar.child(sep());
            widths.push(tw::SEPARATOR);
            for (key, pct) in [("itb-w25", 25u8), ("itb-w50", 50), ("itb-w75", 75), ("itb-w100", 100)].into_iter().filter(|p| !tight || p.1 != 25) {
                let text = format!("{pct}%");
                let lw = f32::from(window.text_system().shape_line(text.clone().into(), px(g.text), &[style.to_run(text.len())], None).width);
                let on = now.is_some_and(|f| (f * 100. - pct as f32).abs() < 0.5);
                bar = bar.child(
                    Toggle::new(key).label(text).pressed(on)
                        .tip_above(match pct { 25 => crate::settings::tr("页宽的 25%", "25% of the page"), 50 => crate::settings::tr("页宽的 50%", "50% of the page"), 75 => crate::settings::tr("页宽的 75%", "75% of the page"), _ => crate::settings::tr("页宽的 100%", "100% of the page") }, None)
                        .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            e.set_image_fraction(id, pct as f32 / 100., window, cx);
                        })),
                );
                widths.push((lw + 20.).max(32.));
            }
        }
        if !cropping {
            bar = bar
                .child(sep())
                .child(
                    btn("itb-zoom", "maximize")
                        .tip_above(pick("Zoom Image", "查看大图"), None)
                        .on_mouse_down(MouseButton::Left, act(|e, id, window, cx| e.open_lightbox(id, window, cx))),
                );
            widths.extend([tw::SEPARATOR, tw::BUTTON]);
            if can_annotate_src(&self.img, src, self.read_only) {
                bar = bar.child(
                    btn("itb-annotate", "pen-line")
                        .tip_above(pick("Annotate Image", "批注图片"), None)
                        .on_mouse_down(MouseButton::Left, act(|e, id, window, cx| e.open_lightbox_annotate(id, window, cx))),
                );
                widths.push(tw::BUTTON);
            }
            if row && !self.read_only {
                bar = bar.child(
                    btn("itb-detach", "unlink")
                        .tip_above(pick("Detach to Standalone Image", "拆分为独立图片"), None)
                        .on_mouse_down(MouseButton::Left, act(|e, id, window, cx| e.detach_image_from_row(id, window, cx))),
                );
                widths.push(tw::BUTTON);
            }
            bar = bar.child(sep()).child(
                btn("itb-copy", "copy")
                    .tip_above(crate::settings::text("复制"), None)
                    .on_mouse_down(MouseButton::Left, act(|e, id, _, cx| {
                        if e.copy_image(id, cx) { e.toast_kind(ToastKind::Success, crate::settings::text("已复制图片"), cx); }
                    })),
            );
            widths.extend([tw::SEPARATOR, tw::BUTTON]);
        }
        let copy_btn = |id: &'static str, text: String, tip: String, done: &'static str| {
            btn(id, "link").tip_label(tip, crate::ui::TipSide::Above)
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    match crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().as_mut() {
                        Some(f) => *f = crate::clipboard::FakeClipboard { text: text.clone(), ..Default::default() },
                        None => cx.write_to_clipboard(ClipboardItem::new_string(text.clone())),
                    }
                    e.toast_kind(ToastKind::Success, done, cx);
                }))
        };
        let fit = |full: &str| {
            let mut style = window.text_style();
            style.font_family = crate::theme::ui_family().into();
            let line_w = |t: &str| f32::from(window.text_system().shape_line(t.to_string().into(), px(12.), &[style.to_run(t.len())], None).width);
            let room = (480_f32).min(f32::from(viewport.size.width) - 32.) - 2. * crate::design::geo().tip_px;
            let (mut shown, mut keep) = (full.to_string(), full.chars().count());
            let mut lw = line_w(&shown);
            while lw > room && keep > 8 {
                keep = (keep as f32 * room / lw).floor().min(keep as f32 - 1.) as usize;
                shown = cut_middle(full, keep);
                lw = line_w(&shown);
            }
            shown
        };
        if (src.starts_with("http://") || src.starts_with("https://")) && !cropping {
            bar = bar.child(sep()).child(copy_btn("itb-link", src.to_string(), format!("{}\n{}", fit(src), crate::settings::tr("复制链接", "Copy Link")), crate::settings::tr("已复制链接", "Link copied")));
            widths.extend([tw::SEPARATOR, tw::BUTTON]);
        } else if let Some((path, there)) = self.img.on_disk(src).filter(|_| !cropping) {
            let target = if there { Some(path.clone()) } else { nearest_dir(&path) };
            let target = target.filter(|_| crate::local_folders::can_reveal() && !tight);
            bar = bar.child(sep());
            widths.push(tw::SEPARATOR);
            let abs = crate::copy_path::shown(&path);
            bar = bar.child(copy_btn("itb-path", abs.clone(), format!("{}\n{}", fit(&abs), crate::settings::tr("复制图片路径", "Copy Image Path")), crate::settings::tr("已复制", "Copied")));
            widths.push(tw::BUTTON);
            if let Some(target) = target {
                bar = bar.child(
                    Button::ghost("itb-reveal").sized(ButtonSize::Sm).icon("folder")
                        .tip_above(crate::local_folders::show_in_files(), None)
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            if target.fs_is_dir() { cx.open_with_system(&target) } else { cx.reveal_path(&target) }
                        }),
                );
                widths.push(tw::BUTTON);
            }
        }
        if !cropping && !self.read_only {
            bar = bar.child(sep()).child(
                btn("itb-delete", "trash-2")
                    .tip_above(pick("Delete Image", "删除图片"), None)
                    .on_mouse_down(MouseButton::Left, act(|e, id, window, cx| e.delete_image_block(id, window, cx))),
            );
            widths.extend([tw::SEPARATOR, tw::BUTTON]);
        }
        let (_, w) = toolbar_layout(&widths);
        let x = clampf(f32::from(rect.center().x) - w / 2., f32::from(viewport.left()) + 8., f32::from(viewport.right()) - w - 8.);
        let above = f32::from(rect.top()) - 8. - TOOLBAR_H;
        let bottom = f32::from(viewport.bottom()) - 8. - TOOLBAR_H;
        let y = if above >= f32::from(viewport.top()) { above } else { f32::from(rect.bottom()) + 8. };
        let y = if y > bottom { (f32::from(viewport.top()) + 8.).min(bottom) } else { y };
        Some(at(self.rel(point(px(x), px(y))), Anchor::TopLeft, bar))
    }

    pub(super) fn edit_caption(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if self.img.crop.is_some() {
            self.save_crop(false, window, cx);
        }
        if let Some(BlockKind::Image { caption, .. }) = self.core.block_mut(id).map(|b| &mut b.kind)
            && caption.is_none()
        {
            *caption = Some(String::new());
        }
        self.img.caption_focus = Some(id);
        if let Some(f) = self.caption_field(id) {
            window.focus(&f.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn caption_blurred(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if self.img.caption_focus == Some(id) {
            self.img.caption_focus = None;
        }
        if let Some(BlockKind::Image { caption, .. }) = self.core.block_mut(id).map(|b| &mut b.kind)
            && caption.as_deref() == Some("")
        {
            *caption = None;
        }
        cx.notify();
    }

    pub(super) fn image_row_column_count(&self, target: BlockId) -> usize {
        let Some(col) = self.core.parent_of(target).filter(|c| matches!(c.kind, BlockKind::Column { .. })) else {
            return 1;
        };
        self.core
            .parent_of(col.id)
            .filter(|g| fdl_core::picture::picture_row(g))
            .map_or(1, |g| g.children.len())
    }

    pub(super) fn detach_image_from_row(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.core.in_picture_row(id) {
            return;
        }
        if super::drag::detach_image_from_row_in_core(&mut self.core, id) {
            self.changed_preserving_viewport(window, cx);
            return;
        }
        let Some(col) = self.core.parent_of(id) else { return };
        let Some(grid_id) = self.core.parent_of(col.id).map(|g| g.id) else { return };
        if self.core.move_blocks(&[id], grid_id, DropPlace::After) {
            self.changed_preserving_viewport(window, cx);
        }
    }

    pub(super) fn delete_image_block(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.core.kind_of(id), Some(BlockKind::Image { .. })) {
            return;
        }
        self.core.select_block(id);
        self.core.delete_selected_blocks();
        self.changed_preserving_viewport(window, cx);
    }

    fn open_lightbox(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids = vec![];
        self.core.doc.for_each_block(&mut |b: &Block| {
            if matches!(b.kind, BlockKind::Image { .. }) {
                ids.push(b.id);
            }
        });
        let ix = ids.iter().position(|i| *i == id).unwrap_or(0);
        self.open_viewer(ids, ix, None, window, cx);
    }

    pub(super) fn open_lightbox_annotate(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_lightbox(id, window, cx);
        self.toggle_annotate(window, cx);
    }

    pub(super) fn open_diagram(&mut self, id: BlockId, d: crate::mermaid::Diagram, window: &mut Window, cx: &mut Context<Self>) {
        self.open_viewer(vec![id], 0, Some(d), window, cx);
    }

    fn open_viewer(&mut self, ids: Vec<BlockId>, ix: usize, diagram: Option<crate::mermaid::Diagram>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.img.lightbox.take() {
            if let Some((_, _, Some(im))) = old.rotated { let _ = window.drop_image(im); }
            if let Some(Some(im)) = old.diagram_hi { let _ = window.drop_image(im); }
            for im in old.thumbs.into_inner().into_values().flatten() { let _ = window.drop_image(im); }
        }
        let diagram_task = diagram.as_ref().and_then(|d| d.viewer(window, cx));
        let diagram_id = diagram.as_ref().map(|d| d.image.id());
        let now = Instant::now();
        let vp = window.viewport_size();
        self.img.lightbox = Some(Lightbox {
            ids,
            ix,
            scale: 1.,
            tx: 0.,
            ty: 0.,
            vp: (f32::from(vp.width), f32::from(vp.height)),
            need_fit: true,
            rot: 0,
            orig: false,
            opened: now,
            closing: None,
            chrome: false,
            chrome_t: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
            last_move: now,
            press: None,
            moved: false,
            rotated: None,
            thumbs: RefCell::default(),
            fit: 0.,
            diagram,
            diagram_hi: diagram_task.as_ref().map(|_| None),
            diagram_gen: crate::mermaid::generation(),
            diagram_dark: crate::theme::dark(),
            annotator: None,
        });
        if let Some(task) = diagram_task {
            cx.spawn_in(window, async move |this, cx| {
                let Some(im) = task.await else { return };
                let _ = this.update_in(cx, |e, window, cx| match &mut e.img.lightbox {
                    Some(lb) if lb.diagram.as_ref().map(|d| d.image.id()) == diagram_id && lb.closing.is_none() => {
                        if let Some(Some(old)) = lb.diagram_hi.replace(Some(im)) {
                            let _ = window.drop_image(old);
                        }
                        cx.notify();
                    }
                    _ => {
                        let _ = window.drop_image(im);
                    }
                });
            })
            .detach();
        }
        window.focus(&self.img.lb_focus, cx);
        cx.notify();
    }

    pub(super) fn toggle_annotate(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let cur = {
            let Some(lb) = self.img.lightbox.as_mut() else { return };
            if lb.diagram.is_some() {
                return;
            }
            if lb.annotator.is_some() {
                lb.annotator = None;
                if lb.rot != 0 {
                    lb.rot = 0;
                    lb.tx = 0.;
                    lb.ty = 0.;
                    lb.need_fit = true;
                }
                return cx.notify();
            }
            *lb.ids.get(lb.ix).unwrap_or(&BlockId(0))
        };
        let Some(BlockKind::Image { src, crop, .. }) = self.core.kind_of(cur) else { return };
        if !can_annotate_src(&self.img, src, self.read_only) {
            return;
        }
        let base_crop = valid_crop(*crop);
        let Some((path, ..)) = self.lb_source(cur) else { return };
        let vault_root = resolve_annotate_vault_root(
            self.doc_dir.as_deref(),
            &path,
            crate::store::Store::active_dir(),
        );
        if let Some(lb) = &mut self.img.lightbox {
            lb.annotator = Some(super::image_annotate::AnnotatorState::new(
                cur,
                path,
                base_crop,
                vault_root,
                None,
            ));
            if lb.rot != 0 {
                lb.rot = 0;
                lb.tx = 0.;
                lb.ty = 0.;
                lb.need_fit = true;
            }
            lb.chrome = true;
            lb.chrome_t = Instant::now();
            cx.notify();
        }
    }

    pub(super) fn annotate_pointer_down(&mut self, pos: Point<Pixels>, rect: (f32, f32, f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            let pt = super::image_annotate::screen_to_norm(pos, rect, ann.session.doc.rotation);
            ann.pointer_down(pt, window, cx);
            cx.notify();
        }
    }

    pub(super) fn annotate_pointer_move(&mut self, pos: Point<Pixels>, rect: (f32, f32, f32, f32), cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            let pt = super::image_annotate::screen_to_norm(pos, rect, ann.session.doc.rotation);
            if ann.pointer_move(pt) {
                cx.notify();
            }
        }
    }

    pub(super) fn annotate_pointer_up(&mut self, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
            && ann.pointer_up()
        {
            cx.notify();
        }
    }

    pub(super) fn annotate_set_tool(&mut self, tool: fdl_core::image_annotate::AnnotateTool, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.session.tool = tool;
            cx.notify();
        }
    }

    pub(super) fn annotate_set_color(&mut self, color: fdl_core::image_annotate::RgbaColor, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.session.color = color;
            cx.notify();
        }
    }

    pub(super) fn annotate_set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.session.stroke_width = width;
            cx.notify();
        }
    }

    pub(super) fn annotate_rotate(&mut self, cx: &mut Context<Self>) {
        let rotated = if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.session.rotate_cw();
            lb.rot = super::image_annotate::cw_to_lb_rot(ann.session.doc.rotation);
            lb.tx = 0.;
            lb.ty = 0.;
            lb.need_fit = true;
            true
        } else {
            false
        };
        if rotated {
            self.lb_clamp();
            cx.notify();
        }
    }

    pub(super) fn annotate_undo(&mut self, cx: &mut Context<Self>) {
        let changed = if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
            && ann.session.undo()
        {
            let rot = super::image_annotate::cw_to_lb_rot(ann.session.doc.rotation);
            if lb.rot != rot {
                lb.rot = rot;
                lb.tx = 0.;
                lb.ty = 0.;
                lb.need_fit = true;
            }
            true
        } else {
            false
        };
        if changed {
            self.lb_clamp();
            cx.notify();
        }
    }

    pub(super) fn annotate_redo(&mut self, cx: &mut Context<Self>) {
        let changed = if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
            && ann.session.redo()
        {
            let rot = super::image_annotate::cw_to_lb_rot(ann.session.doc.rotation);
            if lb.rot != rot {
                lb.rot = rot;
                lb.tx = 0.;
                lb.ty = 0.;
                lb.need_fit = true;
            }
            true
        } else {
            false
        };
        if changed {
            self.lb_clamp();
            cx.notify();
        }
    }

    pub(super) fn annotate_commit_text(&mut self, cx: &mut Context<Self>) {
        let text = self
            .img
            .lightbox
            .as_ref()
            .and_then(|lb| lb.annotator.as_ref())
            .and_then(|ann| ann.text_field.as_ref())
            .map(|(f, _)| f.read(cx).text.clone())
            .unwrap_or_default();
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.commit_text(&text);
            cx.notify();
        }
    }

    pub(super) fn annotate_cancel_text(&mut self, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.text_anchor = None;
            ann.text_field = None;
            cx.notify();
        }
    }

    pub(super) fn annotate_open_save_modal(&mut self, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.open_save_modal();
            cx.notify();
        }
    }

    pub(super) fn annotate_close_save_modal(&mut self, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox
            && let Some(ann) = &mut lb.annotator
        {
            ann.save_modal = None;
            cx.notify();
        }
    }

    pub(super) fn annotate_exit(&mut self, cx: &mut Context<Self>) {
        if let Some(lb) = &mut self.img.lightbox {
            lb.annotator = None;
            if lb.rot != 0 {
                lb.rot = 0;
                lb.tx = 0.;
                lb.ty = 0.;
                lb.need_fit = true;
            }
            cx.notify();
        }
    }

    pub(super) fn annotate_commit_save(
        &mut self,
        mode: super::image_annotate::SaveMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            self.read_only_toast(cx);
            return;
        }
        let (vault_root, source_path, base_crop, active_doc_path, block_id, expected_scan, doc) = {
            let Some(lb) = &mut self.img.lightbox else { return };
            let Some(ann) = &mut lb.annotator else { return };
            let Some(modal) = &mut ann.save_modal else { return };
            if modal.saving {
                return;
            }
            modal.saving = true;
            modal.error = None;
            modal.concurrent_warning = None;
            (
                ann.vault_root.clone(),
                ann.source_path.clone(),
                ann.base_crop,
                ann.active_doc_path.clone(),
                ann.block_id,
                modal.scan.clone(),
                ann.session.doc.clone(),
            )
        };
        cx.notify();
        let vault_root_cb = vault_root.clone();
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = bg
                .spawn(async move {
                    super::image_annotate::execute_save_mode(
                        mode,
                        &vault_root,
                        &source_path,
                        base_crop,
                        active_doc_path.as_deref(),
                        &expected_scan,
                        &doc,
                    )
                })
                .await;
            let _ = this.update_in(cx, |e, window, cx| match result {
                super::image_annotate::SaveExecution::SavedCopy { new_path, new_rel } => {
                    if let Some(lb) = &mut e.img.lightbox {
                        lb.annotator = None;
                        if lb.rot != 0 {
                            lb.rot = 0;
                            lb.tx = 0.;
                            lb.ty = 0.;
                            lb.need_fit = true;
                        }
                    }
                    let mdz = crate::export_formats::MdzRegistry::shared();
                    if mdz.register_staged_asset(&e.doc_id, &new_path) {
                        e.changed_preserving_viewport(window, cx);
                    }
                    let msg = crate::localized_format!("已保存批注副本：{}", "Saved annotated copy: {}", new_rel);
                    e.toast_kind(ToastKind::Success, &msg, cx);
                    cx.notify();
                }
                super::image_annotate::SaveExecution::OverwroteCurrent { new_path, new_rel } => {
                    e.core.checkpoint(EditKind::Other);
                    let in_vault = new_path.starts_with(&vault_root_cb)
                        || new_path.fs_canonicalize().ok().zip(vault_root_cb.fs_canonicalize().ok()).is_some_and(|(p, v)| p.starts_with(&v));
                    if let Some(BlockKind::Image { src, height, crop, .. }) = e.core.block_mut(block_id).map(|b| &mut b.kind) {
                        *src = if !e.markdown && new_rel.contains('/') && in_vault {
                            new_rel.clone()
                        } else {
                            new_path.to_string_lossy().into_owned()
                        };
                        *crop = None;
                        *height = None;
                    }
                    let _ = crate::export_formats::MdzRegistry::shared().register_staged_asset(&e.doc_id, &new_path);
                    e.img.dims.borrow_mut().remove(&new_path);
                    e.img.generation = e.img.generation.wrapping_add(1);
                    if let Some(lb) = &mut e.img.lightbox {
                        if let Some((_, _, Some(im))) = lb.rotated.take() {
                            let _ = window.drop_image(im);
                        }
                        lb.thumbs.borrow_mut().remove(&new_path);
                        lb.annotator = None;
                        lb.rot = 0;
                        lb.tx = 0.;
                        lb.ty = 0.;
                        lb.need_fit = true;
                    }
                    e.changed_preserving_viewport(window, cx);
                    e.toast_kind(
                        ToastKind::Success,
                        crate::settings::tr("已保存并仅更新当前文档引用", "Updated current document reference"),
                        cx,
                    );
                }
                super::image_annotate::SaveExecution::OverwroteAll { path, ref_count } => {
                    let mut clear_ids = Vec::new();
                    e.core.doc.for_each_block(&mut |b: &Block| {
                        if let BlockKind::Image { src, crop, height, .. } = &b.kind
                            && (crop.is_some() || height.is_some())
                            && (b.id == block_id || e.img.local(src).as_deref() == Some(path.as_path()))
                        {
                            clear_ids.push(b.id);
                        }
                    });
                    invalidate_cached_picture(&path, window, cx);
                    e.img.dims.borrow_mut().remove(&path);
                    e.img.generation = e.img.generation.wrapping_add(1);
                    if let Some(lb) = &mut e.img.lightbox {
                        if let Some((_, _, Some(im))) = lb.rotated.take() {
                            let _ = window.drop_image(im);
                        }
                        lb.thumbs.borrow_mut().remove(&path);
                        lb.annotator = None;
                        lb.rot = 0;
                        lb.tx = 0.;
                        lb.ty = 0.;
                        lb.need_fit = true;
                    }
                    if !clear_ids.is_empty() {
                        e.core.checkpoint(EditKind::Other);
                        for bid in clear_ids {
                            if let Some(BlockKind::Image { crop, height, .. }) = e.core.block_mut(bid).map(|b| &mut b.kind) {
                                *crop = None;
                                *height = None;
                            }
                        }
                        e.changed_preserving_viewport(window, cx);
                    } else if crate::export_formats::MdzRegistry::shared().get(&e.doc_id).is_some() {
                        e.changed_preserving_viewport(window, cx);
                    }
                    let msg = crate::localized_format!(
                        "已覆盖原图（原文件已备份至回收站，影响 {} 篇文档）",
                        "Overwrote image (original backed up to Trash; {} doc(s) affected)",
                        ref_count
                    );
                    e.toast_kind(ToastKind::Success, &msg, cx);
                    cx.notify();
                }
                super::image_annotate::SaveExecution::ConcurrentChange(fresh_scan) => {
                    if let Some(lb) = &mut e.img.lightbox
                        && let Some(ann) = &mut lb.annotator
                        && let Some(modal) = &mut ann.save_modal
                    {
                        modal.saving = false;
                        modal.scan = fresh_scan;
                        modal.concurrent_warning = Some(
                            pick(
                                "References changed while confirming. Review the refreshed list and click again.",
                                "确认期间引用列表发生变化，请核对刷新后的引用列表后再次确认。",
                            )
                            .to_string(),
                        );
                    }
                    cx.notify();
                }
                super::image_annotate::SaveExecution::Failed(err) => {
                    if let Some(lb) = &mut e.img.lightbox
                        && let Some(ann) = &mut lb.annotator
                        && let Some(modal) = &mut ann.save_modal
                    {
                        modal.saving = false;
                        modal.error = Some(err);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn release_lightbox_images(&mut self, cx: &mut App) {
        if let Some(old) = self.img.lightbox.take() {
            if let Some((_, _, Some(im))) = old.rotated { cx.drop_image(im, None); }
            if let Some(Some(im)) = old.diagram_hi { cx.drop_image(im, None); }
            for im in old.thumbs.into_inner().into_values().flatten() { cx.drop_image(im, None); }
        }
        self.img.chrome_task = None;
    }

    pub(super) fn close_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        if lb.closing.is_none() {
            lb.closing = Some(Instant::now());
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn lb_source(&self, id: BlockId) -> Option<(PathBuf, [f32; 4], f32, f32)> {
        let BlockKind::Image { src, crop, .. } = self.core.kind_of(id)? else { return None };
        let p = self.img.local(src)?;
        let c = valid_crop(*crop).unwrap_or(FULL);
        let (w, h) = match self.img.dims(&p) {
            Some((w, h)) => (w * (c[2] - c[0]), h * (c[3] - c[1])),
            None => self.image_geo(id).map(|(g, _)| (g.w, g.h))?,
        };
        Some((p, c, w, h))
    }

    fn lb_size(&self) -> Option<(f32, f32)> {
        let lb = self.img.lightbox.as_ref()?;
        if let Some(d) = &lb.diagram { return Some(d.size) }
        let (_, _, w, h) = self.lb_source(*lb.ids.get(lb.ix)?)?;
        Some(if lb.rot % 2 == 1 { (h, w) } else { (w, h) })
    }

    fn lb_fit(&mut self) {
        let Some((w, h)) = self.lb_size() else { return };
        let Some(lb) = &mut self.img.lightbox else { return };
        let (vw, vh) = lb.vp;
        if lb.diagram.is_some() {
            lb.scale = 2f32.min(0.95 * vw / w).min(0.9 * vh / h);
            (lb.tx, lb.ty) = (0., 0.);
        } else {
            lb.scale = fit_scale(w, h, vw, vh);
            lb.tx = 0.;
            lb.ty = if h / w > 2.4 && h >= vh && w > 400. { (h * lb.scale - vh) / 2. } else { 0. };
        }
        lb.need_fit = false;
    }

    fn lb_clamp(&mut self) {
        let Some((w, h)) = self.lb_size() else { return };
        let Some(lb) = &mut self.img.lightbox else { return };
        let fix = |t: f32, size: f32, vp: f32| if size <= vp { 0. } else { clampf(t, -(size - vp) / 2., (size - vp) / 2.) };
        lb.tx = fix(lb.tx, w * lb.scale, lb.vp.0);
        lb.ty = fix(lb.ty, h * lb.scale, lb.vp.1);
    }

    fn lb_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        let s = clampf(lb.scale * factor, 0.1, 5.);
        let k = s / lb.scale;
        lb.scale = s;
        lb.tx *= k;
        lb.ty *= k;
        lb.orig = false;
        self.lb_clamp();
        cx.notify();
    }

    fn lb_zoom_at(&mut self, factor: f32, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(lb) = &self.img.lightbox else { return };
        let (old, (tx, ty)) = (lb.scale, (lb.tx, lb.ty));
        let vp = window.viewport_size();
        let (px_, py_) = (f32::from(at.x) - f32::from(vp.width) / 2., f32::from(at.y) - f32::from(vp.height) / 2.);
        self.lb_zoom(factor, cx);
        let Some(lb) = &mut self.img.lightbox else { return };
        let k = lb.scale / old;
        (lb.tx, lb.ty) = (px_ - (px_ - tx) * k, py_ - (py_ - ty) * k);
        self.lb_clamp();
    }

    pub fn has_lightbox(&self) -> bool {
        self.img.lightbox.is_some()
    }

    pub(crate) fn zoom_lightbox(&mut self, up: Option<bool>, cx: &mut Context<Self>) {
        match up {
            Some(true) => self.lb_zoom(1.15, cx),
            Some(false) => self.lb_zoom(1. / 1.15, cx),
            None => self.lb_toggle(cx),
        }
    }

    fn lb_pinch(&mut self, ev: &PinchEvent, cx: &mut Context<Self>) {
        self.lb_zoom((1. + ev.delta).max(0.2), cx);
        if matches!(ev.phase, TouchPhase::Ended | TouchPhase::Cancelled) && let Some(lb) = &mut self.img.lightbox && lb.fit > 0. && lb.scale < lb.fit {
            (lb.scale, lb.tx, lb.ty) = (lb.fit, 0., 0.);
            cx.notify();
        }
    }

    fn lb_go(&mut self, d: isize, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        if lb.annotator.is_some() {
            return;
        }
        let ix = lb.ix as isize + d;
        if ix < 0 || ix as usize >= lb.ids.len() {
            return;
        }
        lb.ix = ix as usize;
        lb.rot = 0;
        lb.need_fit = true;
        lb.orig = false;
        cx.notify();
    }

    fn lb_toggle(&mut self, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        if lb.orig && (lb.scale - 1.).abs() < 0.01 {
            self.lb_fit();
        } else {
            lb.scale = 1.;
            lb.tx = 0.;
            lb.ty = 0.;
            lb.orig = true;
            self.lb_clamp();
        }
        cx.notify();
    }

    fn lb_rotate(&mut self, cx: &mut Context<Self>) {
        if self.img.lightbox.as_ref().is_some_and(|lb| lb.annotator.is_some()) {
            self.annotate_rotate(cx);
            return;
        }
        let Some(lb) = &mut self.img.lightbox else { return };
        if lb.diagram.is_some() { return }
        lb.rot = (lb.rot + 1) % 4;
        lb.tx = 0.;
        lb.ty = 0.;
        self.lb_clamp();
        cx.notify();
    }

    fn lb_show_chrome(&mut self, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        lb.last_move = Instant::now();
        if !lb.chrome {
            lb.chrome = true;
            lb.chrome_t = Instant::now();
            cx.notify();
        }
        self.img.chrome_task = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |e, cx| {
                if let Some(lb) = &mut e.img.lightbox
                    && lb.chrome
                    && lb.annotator.is_none()
                    && lb.last_move.elapsed() >= Duration::from_millis(4990)
                {
                    lb.chrome = false;
                    lb.chrome_t = Instant::now();
                    cx.notify();
                }
            });
        }));
    }

    fn lb_download(&mut self, cx: &mut Context<Self>) {
        let Some(lb) = &self.img.lightbox else { return };
        if let Some(d) = &lb.diagram {
            let bytes = d.image.bytes.clone();
            let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
            let rx = cx.prompt_for_new_path(&dir, Some("diagram.svg"));
            cx.spawn(async move |_, _| {
                if let Ok(Ok(Some(dest))) = rx.await { let _ = fdl_core::vfs::write(&dest, &bytes); }
            })
            .detach();
            return;
        }
        let Some((path, crop, _, _)) = lb.ids.get(lb.ix).and_then(|id| self.lb_source(*id)) else { return };
        let fmt = image::ImageReader::open(&path).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.format());
        let ext = fmt.and_then(|f| f.extensions_str().first().copied()).unwrap_or("png");
        let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("image.{ext}")));
        let bg = cx.background_executor().clone();
        cx.spawn(async move |_, _| {
            let Ok(Ok(Some(dest))) = rx.await else { return };
            bg.spawn(async move {
                if crop == FULL {
                    let _ = fdl_core::vfs::copy(&path, &dest);
                } else if let Some(im) = decode_shown(&path) {
                    let (w, h) = (im.width() as f32, im.height() as f32);
                    let (x, y) = ((crop[0] * w).round() as u32, (crop[1] * h).round() as u32);
                    let (cw, ch) = (((crop[2] - crop[0]) * w).round().max(1.) as u32, ((crop[3] - crop[1]) * h).round().max(1.) as u32);
                    let _ = im.crop_imm(x, y, cw, ch).save(&dest);
                }
            })
            .await;
        })
        .detach();
    }

    fn lb_ensure_rotated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lb) = &mut self.img.lightbox else { return };
        let Some(&id) = lb.ids.get(lb.ix) else { return };
        let rot = lb.rot;
        if rot == 0 || lb.rotated.as_ref().is_some_and(|(r, i, _)| *r == rot && *i == id) {
            return;
        }
        if let Some((_, _, Some(old))) = lb.rotated.take() {
            let _ = window.drop_image(old);
        }
        lb.rotated = Some((rot, id, None));
        let Some((path, crop, _, _)) = self.lb_source(id) else { return };
        let task = cx.background_executor().spawn(async move { decode_rotated(&path, crop, rot) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(im) = task.await else { return };
            let _ = this.update_in(cx, |e, window, cx| match &mut e.img.lightbox {
                Some(lb) if matches!(lb.rotated, Some((r, i, None)) if r == rot && i == id) => {
                    lb.rotated = Some((rot, id, Some(im)));
                    cx.notify();
                }
                _ => {
                    let _ = window.drop_image(im);
                }
            });
        })
        .detach();
    }

    pub(super) fn tick_image_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_active_drag() {
            self.img.file_drop = None;
        }
        let typing = self
            .captions
            .iter()
            .find(|(id, (f, _))| f.read(cx).focus_handle(cx).is_focused(window) && matches!(self.core.kind_of(**id), Some(BlockKind::Image { .. })))
            .map(|(id, _)| *id);
        if let Some(id) = self.img.caption_focus
            && typing != Some(id)
        {
            self.caption_blurred(id, cx);
        }
        self.img.caption_focus = typing;
        let Some(lb) = &mut self.img.lightbox else { return };
        if lb.closing.is_some_and(|t| t.elapsed().as_secs_f32() >= FADE) {
            if let Some((_, _, Some(im))) = lb.rotated.take() {
                let _ = window.drop_image(im);
            }
            if let Some(Some(im)) = lb.diagram_hi.take() {
                let _ = window.drop_image(im);
            }
            for im in lb.thumbs.take().into_values().flatten() { let _ = window.drop_image(im); }
            self.img.lightbox = None;
            self.img.chrome_task = None;
            return;
        }
        let vp = window.viewport_size();
        let vp = (f32::from(vp.width), f32::from(vp.height));
        if lb.vp != vp {
            lb.vp = vp;
            lb.need_fit = true;
        }
        let animating = lb.opened.elapsed().as_secs_f32() < FADE || lb.closing.is_some() || lb.chrome_t.elapsed().as_secs_f32() < FADE;
        let cur = lb.ids.get(lb.ix).copied();
        let diagram = lb.diagram.is_some();
        let gone = |id: BlockId| if diagram { !matches!(self.core.kind_of(id), Some(BlockKind::Code { lang, .. }) if lang == crate::mermaid::LANG) } else { self.lb_source(id).is_none() };
        if cur.is_none_or(gone) {
            if let Some(lb) = &mut self.img.lightbox
                && lb.closing.is_none()
            {
                lb.closing = Some(Instant::now());
                window.focus(&self.focus, cx);
            }
            window.request_animation_frame();
            return;
        }
        if diagram
            && let Some(cur_id) = cur
            && let Some(lb) = &self.img.lightbox
            && (lb.diagram_gen != crate::mermaid::generation() || lb.diagram_dark != crate::theme::dark())
            && let Some(src) = self.core.text_of(cur_id).map(|t| t.text.clone())
        {
            let avail = (self.content_width() - 32.).max(40.);
            let next_d = match crate::mermaid::look(cur_id.0, &src, avail, window.window_handle().window_id(), cx) {
                crate::mermaid::Look::Ready(d) | crate::mermaid::Look::Pending(Some(d)) | crate::mermaid::Look::Failed(_, Some(d)) => Some(d),
                _ => None,
            };
            if let Some(d) = next_d
                && let Some(lb) = &mut self.img.lightbox
            {
                let changed = lb.diagram.as_ref().is_none_or(|old| old.image.id() != d.image.id());
                lb.diagram_gen = crate::mermaid::generation();
                lb.diagram_dark = crate::theme::dark();
                if changed {
                    if let Some(Some(old_hi)) = lb.diagram_hi.take() {
                        let _ = window.drop_image(old_hi);
                    }
                    let task = d.viewer(window, cx);
                    let diagram_id = d.image.id();
                    lb.diagram = Some(d);
                    lb.diagram_hi = task.as_ref().map(|_| None);
                    lb.need_fit = true;
                    if let Some(task) = task {
                        cx.spawn_in(window, async move |this, cx| {
                            let Some(im) = task.await else { return };
                            let _ = this.update_in(cx, |e, window, cx| match &mut e.img.lightbox {
                                Some(lb) if lb.diagram.as_ref().map(|d| d.image.id()) == Some(diagram_id) && lb.closing.is_none() => {
                                    if let Some(Some(old)) = lb.diagram_hi.replace(Some(im)) {
                                        let _ = window.drop_image(old);
                                    }
                                    cx.notify();
                                }
                                _ => {
                                    let _ = window.drop_image(im);
                                }
                            });
                        })
                        .detach();
                    }
                }
            }
        }
        if self.img.lightbox.as_ref().is_some_and(|l| l.need_fit) {
            self.lb_fit();
            if let Some(lb) = &mut self.img.lightbox { lb.fit = lb.scale; }
        }
        self.lb_ensure_rotated(window, cx);
        if animating {
            window.request_animation_frame();
        }
    }

    pub(super) fn lightbox_el(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lb = self.img.lightbox.as_ref()?;
        let id = *lb.ids.get(lb.ix)?;
        let source = if lb.diagram.is_some() { None } else { Some(self.lb_source(id)?) };
        let (w, h) = self.lb_size()?;
        let (vw, vh) = lb.vp;
        let fade = match lb.closing {
            Some(t) => 1. - (t.elapsed().as_secs_f32() / FADE).min(1.),
            None => ease_out((lb.opened.elapsed().as_secs_f32() / FADE).min(1.)),
        };
        let k = ease_out((lb.chrome_t.elapsed().as_secs_f32() / FADE).min(1.));
        let chrome = if lb.chrome { k } else { 1. - k };
        if !lb.chrome && lb.annotator.is_none() && k >= 1. { crate::devtools::hide_cursor(cx); }
        let (sw, sh) = (w * lb.scale, h * lb.scale);
        let (left, top) = (vw / 2. + lb.tx - sw / 2., vh / 2. + lb.ty - sh / 2.);
        let backdrop = 0.8;
        let can_drag = sw > vw + 0.5 || sh > vh + 0.5;
        let pic = if let Some(d) = &lb.diagram {
            let src = match &lb.diagram_hi {
                Some(Some(hi)) => img(hi.clone()),
                _ => img(d.source()),
            };
            div().absolute().left(px(left)).top(px(top)).w(px(sw)).h(px(sh)).rounded(px(8.)).bg(crate::theme::Theme::code_bg()).child(src.size_full().object_fit(ObjectFit::Fill))
        } else if let Some((path, crop, _, _)) = source.as_ref().filter(|_| lb.rot == 0) {
            let (path, crop) = (path, *crop);
            let (frw, frh) = (crop[2] - crop[0], crop[3] - crop[1]);
            let (fw, fh) = (sw / frw, sh / frh);
            let ready = picture_ready(path, fw.max(fh), cx).is_some();
            let early = if ready { None } else {
                lb.thumbs.borrow_mut().entry(path.clone()).or_insert_with(|| camera_thumb(path).and_then(|im| { let w = im.width(); finish(im, w).ok() })).clone().or_else(|| tiny(path).map(|t| t.0))
            };
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(sw))
                .h(px(sh))
                .overflow_hidden()
                .bg(if ready { gpui::white() } else { theme::rgbaf(255, 255, 255, 0.06) })
                .children(early.map(|im| img(im).absolute().left(px(-crop[0] * fw)).top(px(-crop[1] * fh)).w(px(fw)).h(px(fh)).object_fit(ObjectFit::Fill)))
                .child(
                    picture(path, fw.max(fh))
                        .absolute()
                        .left(px(-crop[0] * fw))
                        .top(px(-crop[1] * fh))
                        .w(px(fw))
                        .h(px(fh))
                        .object_fit(ObjectFit::Fill)
                        .with_loading(|| {
                            div().size_full().flex().items_center().justify_center().child(spinning("lb-loading", 40., theme::rgbaf(255, 255, 255, 0.6), 1.4)).into_any_element()
                        })
                        .id(("lb-img", id.0)),
                )
        } else {
            let base = div().absolute().left(px(left)).top(px(top)).w(px(sw)).h(px(sh));
            match &lb.rotated {
                Some((_, _, Some(im))) => base.bg(gpui::white()).child(img(im.clone()).size_full().object_fit(ObjectFit::Fill)),
                _ => base.flex().items_center().justify_center().child(spinning("lb-loading", 40., theme::rgbaf(255, 255, 255, 0.6), 1.4)),
            }
        };
        let near: Vec<AnyElement> = if lb.diagram.is_some() { vec![] } else {
            let mut ranks: HashMap<Arc<Path>, u32> = HashMap::new();
            if let Some((path, ..)) = &source { ranks.insert(Arc::from(path.as_path()), 0); }
            let near: Vec<_> = [Some(lb.ix + 1), lb.ix.checked_sub(1), Some(lb.ix + 2), lb.ix.checked_sub(2)].into_iter().flatten().filter_map(|i| lb.ids.get(i)).filter_map(|&n| {
                let (path, crop, w, h) = self.lb_source(n)?;
                let s = fit_scale(w, h, vw, vh);
                let long = (w * s / (crop[2] - crop[0])).max(h * s / (crop[3] - crop[1]));
                let rank = ranks.len() as u32;
                ranks.entry(Arc::from(path.as_path())).or_insert(rank);
                Some(picture_eager(&path, long).absolute().left(px(-64.)).top(px(-64.)).size(px(8.)).id(("lb-near", n.0)).into_any_element())
            }).collect();
            rank_pictures(ranks);
            boost_decoders();
            near
        };
        let pic = div()
            .id("lb-pic")
            .absolute()
            .inset_0()
            .children(near)
            .child(pic.id("lb-pic-box").when(can_drag, |d| d.cursor(if lb.press.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })));

        let white = gpui::white();
        let close = div()
            .id("lb-close")
            .absolute()
            .top(px(if cfg!(target_os = "windows") { crate::app::HEADER_H + 12. } else { 20. }))
            .right(px(20.))
            .size(px(40.))
            .rounded_full()
            .bg(theme::rgbaf(0x14, 0x15, 0x17, 0.6))
            .hover(|s| s.bg(theme::rgbaf(0x30, 0x33, 0x35, 0.75)))
            .border_1()
            .border_color(theme::rgbaf(255, 255, 255, 0.1))
            .flex()
            .items_center()
            .justify_center()
            .cursor_control()
            .opacity(chrome)
            .child(icon("x", 20., white))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|e, _, window, cx| {
                    cx.stop_propagation();
                    e.close_lightbox(window, cx);
                }),
            );
        let tool = |key: &'static str, ic: &'static str, tip: &'static str, enabled: bool, f: fn(&mut Editor, &mut Window, &mut Context<Editor>)| {
            div()
                .id(key)
                .size(px(28.))
                .mx(px(4.))
                .rounded(px(ROW_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .tip_above(tip, None)
                .child(icon(ic, 18., white))
                .map(|d| {
                    if enabled {
                        d.cursor_control().hover(|s| s.bg(theme::rgbaf(255, 255, 255, 0.16))).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                f(e, window, cx);
                            }),
                        )
                    } else {
                        d.opacity(0.4)
                    }
                })
        };
        let sep = || div().w(px(1.)).h(px(18.)).mx(px(8.)).my(px(2.)).bg(theme::rgbaf(255, 255, 255, 0.2));
        let label = |s: String, min: f32| div().min_w(px(min)).flex().justify_center().text_size(px(13.)).line_height(px(20.)).text_color(white).child(s);
        let n = lb.ids.len();
        let fitted = lb.orig && (lb.scale - 1.).abs() < 0.01;
        let pill = div()
            .id("lb-pill")
            .h(px(44.))
            .px(px(10.))
            .rounded(px(12.))
            .bg(theme::rgbaf(0x14, 0x15, 0x17, 0.78))
            .border_1()
            .border_color(theme::rgbaf(255, 255, 255, 0.1))
            .shadow(crate::design::shadow::popover())
            .flex()
            .items_center()
            .font_family(theme::ui_family())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(lb.diagram.is_none(), |d| {
                d.child(tool("lb-prev", "chevron-left", crate::settings::text("上一张"), lb.ix > 0 && lb.annotator.is_none(), |e, _, cx| e.lb_go(-1, cx)))
                    .child(label(format!("{}/{}", lb.ix + 1, n), 0.))
                    .child(tool("lb-next", "chevron-right", crate::settings::text("下一张"), lb.ix + 1 < n && lb.annotator.is_none(), |e, _, cx| e.lb_go(1, cx)))
                    .child(sep())
            })
            .child(tool("lb-out", "zoom-out", crate::settings::text("缩小"), lb.scale > 0.1 + 1e-4, |e, _, cx| e.lb_zoom(1. / 1.15, cx)))
            .child(label(format!("{}%", (lb.scale * 100.).round() as i32), 40.))
            .child(tool("lb-in", "zoom-in", crate::settings::text("放大"), lb.scale < 5. - 1e-4, |e, _, cx| e.lb_zoom(1.15, cx)))
            .child(if fitted {
                tool("lb-size", "fit-page", crate::settings::text("适应页面"), true, |e, _, cx| e.lb_toggle(cx))
            } else {
                tool("lb-size", "one-to-one", crate::settings::text("原始尺寸"), true, |e, _, cx| e.lb_toggle(cx))
            })
            .child(sep())
            .when(lb.diagram.is_none(), |d| {
                let can_annotate = matches!(
                    self.core.kind_of(id),
                    Some(BlockKind::Image { src, .. }) if can_annotate_src(&self.img, src, self.read_only)
                );
                d.child(tool("lb-rotate", "rotate-ccw-square", crate::settings::text("旋转"), true, |e, _, cx| e.lb_rotate(cx)))
                    .when(can_annotate, |d| {
                        d.child(tool("lb-annotate", "pen-line", pick("Annotate", "批注"), true, |e, window, cx| e.toggle_annotate(window, cx)))
                    })
            })
            .child(tool("lb-download", "download", crate::settings::text("下载"), true, |e, _, cx| e.lb_download(cx)));
        let pill = div().absolute().bottom(px(20.)).left_0().w(px(vw)).flex().justify_center().opacity(chrome).child(pill);

        let annotating = lb.annotator.is_some();
        let ann_canvas = lb.annotator.as_ref().map(|ann| super::image_annotate::render_annotation_canvas(ann, (left, top, sw, sh), cx));
        let ann_toolbar = lb.annotator.as_ref().map(|ann| super::image_annotate::render_annotate_toolbar(ann, vw, cx));
        let ann_modal = lb.annotator.as_ref().and_then(|ann| super::image_annotate::render_save_modal(ann, cx));

        let layer = div()
            .id("lightbox")
            .key_context("Lightbox")
            .track_focus(&self.img.lb_focus)
            .occlude()
            .relative()
            .w(px(vw))
            .h(px(vh))
            .bg(theme::rgbaf(0, 0, 0, backdrop))
            .opacity(fade)
            .on_action(cx.listener(|e, _: &LbClose, window, cx| {
                if let Some(lb) = &mut e.img.lightbox
                    && let Some(ann) = &mut lb.annotator
                {
                    if ann.save_modal.is_some() {
                        ann.save_modal = None;
                        cx.notify();
                        return;
                    }
                    if ann.text_field.is_some() {
                        ann.text_anchor = None;
                        ann.text_field = None;
                        cx.notify();
                        return;
                    }
                    e.annotate_exit(cx);
                    return;
                }
                e.close_lightbox(window, cx);
            }))
            .on_action(cx.listener(|e, _: &LbPrev, _, cx| e.lb_go(-1, cx)))
            .on_action(cx.listener(|e, _: &LbNext, _, cx| e.lb_go(1, cx)))
            .on_action(cx.listener(|e, _: &LbZoomIn, _, cx| e.lb_zoom(1.15, cx)))
            .on_action(cx.listener(|e, _: &LbZoomOut, _, cx| e.lb_zoom(1. / 1.15, cx)))
            .on_action(cx.listener(|e, _: &LbToggle, _, cx| e.lb_toggle(cx)))
            .on_action(cx.listener(|e, _: &crate::zoom::ZoomInText, _, cx| e.lb_zoom(1.15, cx)))
            .on_action(cx.listener(|e, _: &crate::zoom::ZoomOutText, _, cx| e.lb_zoom(1. / 1.15, cx)))
            .on_action(cx.listener(|e, _: &crate::zoom::ResetTextZoom, _, cx| e.lb_toggle(cx)))
            .on_action(cx.listener(|e, _: &LbFit, _, cx| {
                e.lb_fit();
                if let Some(lb) = &mut e.img.lightbox {
                    lb.orig = false;
                }
                cx.notify();
            }))
            .on_action(cx.listener(|e, _: &LbRotate, _, cx| e.lb_rotate(cx)))
            .on_action(cx.listener(|e, _: &LbUndo, _, cx| e.annotate_undo(cx)))
            .on_action(cx.listener(|e, _: &LbRedo, _, cx| e.annotate_redo(cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|e, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count >= 2 { return }
                    if let Some(lb) = &mut e.img.lightbox {
                        if lb.annotator.is_some() { return }
                        lb.press = Some((ev.position, lb.tx, lb.ty));
                        lb.moved = false;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|e, ev: &MouseMoveEvent, _, cx| {
                e.lb_show_chrome(cx);
                let can_drag = e.lb_size().zip(e.img.lightbox.as_ref()).is_some_and(|((w, h), lb)| w * lb.scale > lb.vp.0 + 0.5 || h * lb.scale > lb.vp.1 + 0.5);
                let Some(lb) = &mut e.img.lightbox else { return };
                if lb.annotator.is_some() { return }
                let Some((from, tx, ty)) = lb.press else { return };
                if ev.pressed_button != Some(MouseButton::Left) {
                    lb.press = None;
                    return cx.notify();
                }
                let d = ev.position - from;
                if f32::from(d.x).hypot(f32::from(d.y)) > 5. {
                    lb.moved = true;
                }
                if can_drag {
                    lb.tx = tx + f32::from(d.x);
                    lb.ty = ty + f32::from(d.y);
                    e.lb_clamp();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|e, _: &MouseUpEvent, window, cx| {
                    let Some(lb) = &mut e.img.lightbox else { return };
                    if lb.annotator.is_some() { return }
                    if lb.press.take().is_some() && !lb.moved {
                        e.close_lightbox(window, cx);
                    }
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|e, ev: &ScrollEvent, window, cx| {
                cx.stop_propagation();
                let (dx, dy, lines) = match ev.delta {
                    ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y), false),
                    ScrollDelta::Lines(l) => (l.x, l.y, true),
                };
                if lines && !ev.modifiers.shift && dy != 0. {
                    return e.lb_zoom_at(1.15f32.powf(dy.clamp(-4., 4.)), ev.position, window, cx);
                }
                let (dx, dy) = if lines { (dx * 150., dy * 150.) } else { (dx, dy) };
                if ev.modifiers.control || ev.modifiers.platform {
                    let f = 1. + dy.abs() / if ev.modifiers.control { 100. } else { 400. };
                    e.lb_zoom(if dy > 0. { f } else { 1. / f }, cx);
                } else if let Some(lb) = &mut e.img.lightbox {
                    lb.tx += 3. * dx;
                    lb.ty += 3. * dy;
                    e.lb_clamp();
                    cx.notify();
                }
            }))
            .child(pic)
            .children(ann_canvas)
            .when(!annotating, |d| d.child(close))
            .children(ann_toolbar)
            .child(pill)
            .children(ann_modal)
            .child(crate::zoom::pinch_area(cx.listener(|e, ev: &PinchEvent, _, cx| e.lb_pinch(ev, cx))));
        let _ = window;
        Some(deferred(anchored().position_mode(AnchoredPositionMode::Window).position(point(px(0.), px(0.))).child(layer)).with_priority(10).into_any_element())
    }

    pub(super) fn toast(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.toast_kind(ToastKind::Error, msg, cx);
    }

    pub(super) fn toast_kind(&mut self, kind: ToastKind, msg: &str, cx: &mut Context<Self>) {
        self.toast_with(crate::design::Toast::new(kind, msg.to_string()), cx);
    }

    pub(super) fn toast_with(&mut self, t: crate::design::Toast, cx: &mut Context<Self>) {
        crate::design::toast::show(self.img.window, t, cx);
    }

    pub(super) fn file_drag_move(&mut self, ev: &DragMoveEvent<ExternalPaths>, _: &mut Window, cx: &mut Context<Self>) {
        let p = ev.event.position;
        let paths = ev.drag(cx).paths().to_vec();
        self.file_drag_over(p, &paths, ev.bounds.contains(&p), cx);
    }

    pub fn file_drag_over(&mut self, p: Point<Pixels>, paths: &[PathBuf], inside: bool, cx: &mut Context<Self>) {
        let pics = !paths.is_empty() && paths.iter().all(|f| is_image_name(f));
        let side = (pics && inside).then(|| self.picture_side_at_for_count(p, None, paths.len())).flatten();
        let d = match side {
            Some((t, before, line)) => Some((t, DropPlace::After, line, Some(before))),
            None if inside => self.file_drop_at(p).map(|(t, pl, l)| (t, pl, l, None)),
            None => None,
        };
        if d != self.img.file_drop {
            self.img.file_drop = d;
            cx.notify();
        }
    }

    pub(super) fn file_drop_line(&self) -> Option<AnyElement> {
        let (_, _, l, side) = self.img.file_drop?;
        let o = self.content_origin.get();
        let h = if side.is_some() { l.size.height } else { px(2.) };
        Some(div().absolute().left(l.left() - o.x).top(l.top() - o.y).w(l.size.width).h(h).rounded(px(1.)).bg(Theme::primary()).into_any_element())
    }

    pub(super) fn drop_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_file_paths(paths.paths(), window, cx)
    }

    pub fn drop_file_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let drop = self.img.file_drop.take();
        let side = drop.and_then(|d| d.3);
        match drop.map(|(t, p, _, _)| (t, p)) {
            Some(target) => self.insert_files(paths, Some(target), side, window, cx),
            None => self.paste_files(paths, window, cx),
        }
    }

    pub(super) fn size_new_image(&self, b: &mut Block) {
        if !matches!(b.kind, BlockKind::Image { .. }) { return }
        if crate::settings::prefs().image_align == "left" { b.align = Align::Left }
        let BlockKind::Image { width, share, .. } = &mut b.kind else { return };
        let page = self.content_width();
        let part = match crate::settings::prefs().image_width.as_str() { "25" => 0.25, "half" | "50" => 0.5, "75" => 0.75, "fit" | "100" => 1., _ => return };
        *width = Some((page * part).round());
        *share = Some(part);
    }

    pub(super) fn gallery(&self, blocks: Vec<Block>, at: Option<BlockId>) -> Vec<Block> {
        let pictures = blocks.iter().filter(|b| matches!(b.kind, BlockKind::Image { .. })).count();
        if pictures < 2 || pictures != blocks.len() || self.markdown || at.is_some_and(|t| self.core.in_columns(t)) { return blocks }
        fdl_core::editor::core::picture_rows(blocks, 3)
    }

    pub(super) fn picture_side_at_for(&self, p: Point<Pixels>, dragged: Option<BlockId>) -> Option<(BlockId, bool, Bounds<Pixels>)> {
        self.picture_side_at_for_count(p, dragged, 1)
    }

    pub(super) fn picture_side_at_for_count(&self, p: Point<Pixels>, dragged: Option<BlockId>, incoming: usize) -> Option<(BlockId, bool, Bounds<Pixels>)> {
        if !self.list.viewport_bounds().contains(&p) {
            return None;
        }
        let incoming = incoming.max(1);
        self.img.boxes.borrow().iter().find_map(|(&target, b)| {
            if dragged == Some(target) {
                return None;
            }
            if let Some(drag_id) = dragged {
                if !self.core.can_move_image_beside(drag_id, target) {
                    return None;
                }
                let same_row = self
                    .core
                    .parent_of(target)
                    .and_then(|c| self.core.parent_of(c.id))
                    .is_some_and(|g| {
                        self.core
                            .parent_of(drag_id)
                            .and_then(|c| self.core.parent_of(c.id))
                            .is_some_and(|dg| dg.id == g.id)
                    });
                if !same_row && self.image_row_column_count(target) + incoming > MAX_IMAGE_ROW_COLS {
                    return None;
                }
            } else if !self.core.takes_images_beside(target) || self.image_row_column_count(target) + incoming > MAX_IMAGE_ROW_COLS {
                return None;
            }
            let edge = b.size.width * 0.25;
            let mid = p.y > b.top() + b.size.height * 0.2 && p.y < b.bottom() - b.size.height * 0.2;
            let left = p.x >= b.left() - px(24.) && p.x <= b.left() + edge;
            let right = p.x >= b.right() - edge && p.x <= b.right() + px(24.);
            (mid && (left || right)).then(|| {
                let x = if left { b.left() - px(4.) } else { b.right() + px(2.) };
                (target, left, Bounds::from_corners(point(x, b.top()), point(x + px(3.), b.bottom())))
            })
        })
    }

    pub(super) fn caret_drop(&self) -> Option<(BlockId, DropPlace)> {
        let h = self.core.sel.head.block;
        match self.core.doc.blocks.first() {
            Some(first) if h == TITLE => Some((first.id, DropPlace::Before)),
            _ if self.core.block(h).is_some() => Some((h, DropPlace::After)),
            _ => self.core.doc.blocks.last().map(|b| (b.id, DropPlace::After)),
        }
    }

    pub(super) fn paste_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let target_block = self.core.paste_target_block();
        if target_block == TITLE || self.core.is_code(target_block) {
            return self.insert_files(paths, self.caret_drop(), None, window, cx);
        }
        let (pics, others): (Vec<&PathBuf>, Vec<&PathBuf>) = paths.iter().partition(|p| {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            takes(&ext)
        });
        let mut blocks = vec![];
        let mut err = None;
        for p in pics {
            match image_block_from_file(p) {
                Ok(b) => blocks.push(b),
                Err(e) => err = Some(e),
            }
        }
        if let Some(e) = err {
            self.toast(e, cx);
        }
        for b in &mut blocks { self.size_new_image(b) }
        if blocks.is_empty() {
            if !others.is_empty() {
                let target = super::file::FileInsert::Paste { sel: self.core.sel, fallback: self.caret_drop() };
                self.import_files(others.into_iter().cloned().collect(), target, window, cx);
            }
            return cx.notify();
        }
        let blocks = self.gallery(blocks, Some(target_block));
        let wrapped = blocks.last().is_some_and(|b| matches!(b.kind, BlockKind::Grid));
        self.core.paste_blocks(blocks);
        if !others.is_empty() {
            let mut after = self.core.sel.head.block;
            if wrapped
                && let Some(col) = self.core.parent_of(after).filter(|b| matches!(b.kind, BlockKind::Column { .. })).map(|b| b.id)
                && let Some(grid) = self.core.parent_of(col).filter(|b| matches!(b.kind, BlockKind::Grid)).map(|b| b.id)
            {
                after = grid;
            }
            self.import_files(others.into_iter().cloned().collect(), super::file::FileInsert::At(after, DropPlace::After), window, cx);
        }
        window.focus(&self.focus, cx);
        self.changed(window, cx);
    }

    pub(super) fn insert_files(&mut self, paths: &[PathBuf], target: Option<(BlockId, DropPlace)>, side: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let (pics, others): (Vec<&PathBuf>, Vec<&PathBuf>) = paths.iter().partition(|p| {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            takes(&ext)
        });
        let mut blocks = vec![];
        let mut err = None;
        for p in pics {
            match image_block_from_file(p) {
                Ok(b) => blocks.push(b),
                Err(e) => err = Some(e),
            }
        }
        if let Some(e) = err {
            self.toast(e, cx);
        }
        for b in &mut blocks { self.size_new_image(b) }
        let Some(last) = blocks.last().map(|b| b.id) else {
            if !others.is_empty() {
                let after = target.map(|(t, p)| super::file::FileInsert::At(t, p)).unwrap_or(super::file::FileInsert::Menu);
                self.import_files(others.into_iter().cloned().collect(), after, window, cx);
            }
            return cx.notify();
        };
        let beside = match (target, side) {
            (Some((t, _)), Some(before)) if self.core.takes_images_beside(t) => Some((t, before)),
            _ => None,
        };
        if beside.is_none() { blocks = self.gallery(blocks, target.map(|(t, _)| t)) }
        let after = blocks.last().map(|b| super::file::FileInsert::At(b.id, DropPlace::After))
            .or_else(|| target.map(|(t, p)| super::file::FileInsert::At(t, p)))
            .unwrap_or(super::file::FileInsert::Menu);
        self.core.begin_group();
        match target {
            _ if let Some((t, before)) = beside && self.core.insert_images_beside(blocks.clone(), t, before) => {}
            Some((t, place)) => self.core.insert_blocks_at(blocks, t, place),
            None => {
                self.core.checkpoint(EditKind::Other);
                self.core.doc.blocks.extend(blocks);
            }
        }
        self.core.end_group();
        if !others.is_empty() {
            self.import_files(others.into_iter().cloned().collect(), after, window, cx);
        }
        self.core.clear_block_sel();
        self.core.cell_sel = None;
        self.core.sel = Selection::caret(Pos::new(last, 0));
        window.focus(&self.focus, cx);
        self.changed(window, cx);
    }

    pub(super) fn start_downloads(&mut self, cx: &mut Context<Self>) {
        let busy = self.img.remote.borrow().values().filter(|s| **s == Remote::Pending).count();
        let queued: Vec<String> = self.img.remote.borrow().iter().filter(|(_, s)| **s == Remote::Queued).map(|(u, _)| u.clone()).take(MAX_DOWNLOADS.saturating_sub(busy)).collect();
        for url in queued {
            self.img.remote.borrow_mut().insert(url.clone(), Remote::Pending);
            let dest = self.img.remote_path(&url);
            let u = url.clone();
            let refs = referers(&u);
            let task = cx.background_executor().spawn(async move { fetch(&u, &dest, &refs, FETCH_FOR) });
            cx.spawn(async move |this, cx| {
                let ok = task.await;
                let _ = this.update(cx, |e, cx| {
                    if ok {
                        e.img.remote.borrow_mut().remove(&url);
                        e.adopt_remote(cx);
                    } else {
                        e.img.remote.borrow_mut().insert(url, Remote::Failed);
                    }
                    e.img.generation += 1;
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

static PASTED: std::sync::Mutex<Vec<(String, Option<PathBuf>)>> = std::sync::Mutex::new(Vec::new());

static PAGES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub(super) fn note_pasted_page(urls: &[String], page: Option<String>) {
    let Some(page) = page else { return };
    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    for u in urls {
        pages.retain(|(x, _)| x != u);
        pages.push((u.clone(), page.clone()));
    }
}

fn referers(url: &str) -> Vec<Option<String>> {
    let page = PAGES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(u, _)| u == url).map(|(_, p)| p.clone());
    let site = url.split_once("://").and_then(|(scheme, rest)| {
        let host = rest.split(['/', '?', '#']).next().filter(|h| !h.is_empty())?;
        Some(format!("{scheme}://{host}/"))
    });
    let mut out: Vec<Option<String>> = vec![];
    for r in [page, site].into_iter().flatten() {
        if !out.contains(&Some(r.clone())) { out.push(Some(r)) }
    }
    out.push(None);
    out
}

impl Editor {
    pub(super) fn adopt_pasted(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        if urls.is_empty() || !crate::settings::prefs().remote_images { return }
        {
            let mut pasted = PASTED.lock().unwrap_or_else(|e| e.into_inner());
            for url in urls {
                self.img.remote.borrow_mut().entry(url.clone()).or_insert(Remote::Queued);
                if !pasted.iter().any(|(u, _)| *u == url) { pasted.push((url, None)); }
            }
        }
        self.adopt_remote(cx);
        cx.notify();
    }

    pub fn adopt_remote(&mut self, cx: &mut Context<Self>) {
        if self.read_only { return }
        let mut pasted = PASTED.lock().unwrap_or_else(|e| e.into_inner());
        if pasted.is_empty() { return }
        let mut srcs = std::collections::HashSet::new();
        self.core.doc.for_each_block(|b| if let BlockKind::Image { src, .. } = &b.kind && src.starts_with("http") { srcs.insert(src.clone()); });
        let mut changed = false;
        pasted.retain_mut(|(url, copy)| {
            if !srcs.contains(url.as_str()) { return true }
            if copy.is_none() {
                let Some(cached) = cached_remote(url) else { return true };
                let Some(p) = adopt_file(&cached) else { return false };
                *copy = Some(p);
            }
            let to = copy.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            changed |= self.core.relink_image(url, &to);
            true
        });
        drop(pasted);
        if changed && !self.core.dirty {
            cx.emit(EditorEvent::Changed);
            cx.notify();
        }
    }
}

pub(super) fn pasted_remote(blocks: &[Block]) -> Vec<String> {
    let mut out = vec![];
    remote_srcs(blocks, &mut out);
    out
}

fn remote_srcs(blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        remote_srcs(&b.children, out);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() { remote_srcs(&cell.blocks, out); }
        }
        if let BlockKind::Image { src, .. } = &b.kind
            && (src.starts_with("http://") || src.starts_with("https://")) && !out.contains(src) {
            out.push(src.clone());
        }
    }
}

fn looks_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || (head.starts_with('<') && head.contains("<svg"))
}

fn adopt_file(cached: &Path) -> Option<PathBuf> {
    let bytes = fdl_core::vfs::read(cached).ok()?;
    if looks_svg(&bytes) { return store_image(&bytes, "svg").ok() }
    let ext = match image::guess_format(&bytes).ok()? {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Gif => "gif",
        image::ImageFormat::WebP => "webp",
        image::ImageFormat::Bmp => "bmp",
        _ => return None,
    };
    store_image(&bytes, ext).ok()
}

const MAX_DOWNLOADS: usize = 4;

const BROWSER_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

const FETCH_FOR: std::time::Duration = std::time::Duration::from_secs(90);

fn fetch(url: &str, dest: &Path, refs: &[Option<String>], within: std::time::Duration) -> bool {
    let until = Instant::now() + within;
    refs.iter().any(|r| Instant::now() < until && download(url, dest, r.as_deref(), until))
        || refs.iter().any(|r| Instant::now() < until && download_in_process(url, dest, r.as_deref()))
}

fn download_in_process(url: &str, dest: &Path, referer: Option<&str>) -> bool {
    use fdl_core::remote::Http;
    if !url.starts_with("https://") { return false }
    let Some(dir) = dest.parent() else { return false };
    if fdl_core::vfs::create_dir_all(dir).is_err() { return false }
    let mut headers = vec![("User-Agent".to_string(), BROWSER_UA.to_string()), ("Accept".to_string(), "image/avif,image/webp,image/png,image/*,*/*;q=0.8".to_string())];
    if let Some(r) = referer { headers.push(("Referer".into(), r.into())) }
    let req = fdl_core::remote::Request { method: "GET".into(), url: url.into(), headers, body: None };
    let Ok(res) = fdl_core::remote::UreqHttp::new(None).send(req) else { return false };
    if !(200..300).contains(&res.status) || !downloaded_picture(&res.body) { return false }
    let tmp = dest.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    let ok = fdl_core::vfs::write(&tmp, &res.body).is_ok() && fdl_core::vfs::rename(&tmp, dest).is_ok();
    if !ok { let _ = fdl_core::vfs::remove_file(&tmp); }
    ok
}

fn downloaded_picture(b: &[u8]) -> bool {
    image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).is_some()
        || looks_svg(b) && svg_size(b).is_some()
}

fn finished(mut child: std::process::Child, until: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(40)),
            _ => { let _ = child.kill(); let _ = child.wait(); return false }
        }
    }
}

fn download(url: &str, dest: &Path, referer: Option<&str>, until: Instant) -> bool {
    let Some(dir) = dest.parent() else { return false };
    let Some(assets) = dir.parent() else { return false };
    if !assets.fs_symlink_metadata().is_ok_and(|m| m.is_dir())
        || fdl_core::vfs::create_dir_all(dir).is_err() || !dir.fs_symlink_metadata().is_ok_and(|m| m.is_dir()) { return false; }
    let tmp = dest.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    let Ok(file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) else { return false };
    let mut curl = std::process::Command::new("curl");
    curl.args(["-q", "-gfsSL", "--proto", "=http,https", "--proto-redir", "=http,https", "--connect-timeout", "15", "--max-time", "60", "--speed-time", "20", "--speed-limit", "1", "--retry", "2", "--retry-delay", "1", "-A", BROWSER_UA])
        .args(referer.map(|r| ["-e", r]).into_iter().flatten())
        .args(cfg!(target_os = "windows").then_some("--ssl-no-revoke"))
        .arg("--")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(file)
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    { use std::os::windows::process::CommandExt; curl.creation_flags(0x0800_0000); }
    let fetched = curl.spawn().is_ok_and(|c| finished(c, until));
    drop(curl);
    let ok = fetched
        && (image::ImageReader::open(&tmp).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.into_dimensions().ok()).is_some()
            || fdl_core::vfs::read(&tmp).is_ok_and(|b| looks_svg(&b) && svg_size(&b).is_some()))
        && fdl_core::vfs::rename(&tmp, dest).is_ok();
    if !ok {
        let _ = fdl_core::vfs::remove_file(&tmp);
    }
    ok
}

fn decode_rotated(path: &Path, crop: [f32; 4], rot: u8) -> Option<Arc<RenderImage>> {
    let im = decode_shown(path)?;
    let (w, h) = (im.width() as f32, im.height() as f32);
    let im = if crop == FULL {
        im
    } else {
        let (x, y) = ((crop[0] * w).round() as u32, (crop[1] * h).round() as u32);
        im.crop_imm(x, y, (((crop[2] - crop[0]) * w).round() as u32).max(1), (((crop[3] - crop[1]) * h).round() as u32).max(1))
    };
    let im = match rot {
        1 => im.rotate270(),
        2 => im.rotate180(),
        3 => im.rotate90(),
        _ => im,
    };
    let mut buf = im.into_rgba8();
    for px in buf.pixels_mut() {
        px.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

pub(super) fn image_block_from(bytes: &[u8], ext: &str) -> Result<Block, &'static str> { image_block_named(&Store::assets_dir(), bytes, ext, None) }

pub(crate) fn clipboard_image_data(img: &gpui::Image) -> Result<(std::borrow::Cow<'_, [u8]>, &'static str), &'static str> {
    if img.bytes.len() as u64 > MAX_BYTES { return Err(TOO_BIG); }
    let ext = match img.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Svg => "svg",
        ImageFormat::Ico | ImageFormat::Pnm => return Err(BAD_FORMAT),
        ImageFormat::Tiff => {
            let im = image::ImageReader::with_format(std::io::Cursor::new(&img.bytes), image::ImageFormat::Tiff)
                .decode().map_err(|_| BAD_DIMS)?;
            let mut png = std::io::Cursor::new(Vec::new());
            im.write_to(&mut png, image::ImageFormat::Png).map_err(|_| BAD_DIMS)?;
            return Ok((std::borrow::Cow::Owned(png.into_inner()), "png"));
        }
    };
    Ok((std::borrow::Cow::Borrowed(&img.bytes), ext))
}

fn image_block_named(assets: &Path, bytes: &[u8], ext: &str, name: Option<&str>) -> Result<Block, &'static str> {
    let path = store_image_in(assets, bytes, ext, name)?;
    let width = if is_svg_ext(&ext.to_ascii_lowercase()) { svg_size(bytes).map(|(w, _)| w.round()) } else { None };
    let mut b = Block::new(
        BlockKind::Image { src_kind: "src".into(), src: path.to_string_lossy().to_string(), width, height: None, caption: None, crop: None, share: None },
        RichText::default(),
    );
    b.align = Align::Center;
    Ok(b)
}

pub(crate) fn store_image(bytes: &[u8], ext: &str) -> Result<PathBuf, &'static str> { store_image_named(bytes, ext, None) }

pub(crate) fn store_image_named(bytes: &[u8], ext: &str, name: Option<&str>) -> Result<PathBuf, &'static str> { store_image_in(&Store::assets_dir(), bytes, ext, name) }

fn store_image_in(assets: &Path, bytes: &[u8], ext: &str, name: Option<&str>) -> Result<PathBuf, &'static str> {
    let mut ext = ext.to_ascii_lowercase();
    if !takes(&ext) {
        return Err(BAD_FORMAT);
    }
    if bytes.len() as u64 > MAX_BYTES {
        return Err(TOO_BIG);
    }
    let drawn;
    let bytes = if is_svg_ext(&ext) {
        drawn = svg_to_png(bytes)?;
        ext = "png".into();
        &drawn[..]
    } else { bytes };
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .ok_or(BAD_DIMS)?;
    let id = uuid::Uuid::new_v4().to_string();
    let name: Option<String> = name.map(|n| n.chars().map(|c| if matches!(c, '/' | '\\' | ':') || c.is_control() { '_' } else { c }).take(80).collect::<String>())
        .map(|n| n.trim().trim_start_matches('.').to_string()).filter(|n| !n.is_empty());
    let file = match name { Some(n) => format!("{}-{n}.{ext}", &id[..8]), None => format!("{id}.{ext}") };
    let _ = fdl_core::vfs::create_dir_all(assets);
    let path = assets.join(file);
    fdl_core::vfs::write(&path, bytes).map_err(|_| BAD_DIMS)?;
    Ok(path)
}

pub(crate) fn image_block_from_file(p: &Path) -> Result<Block, &'static str> { image_block_from_file_in(&Store::assets_dir(), p) }

pub(crate) fn image_block_from_file_in(assets: &Path, p: &Path) -> Result<Block, &'static str> {
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !p.fs_is_file() || !takes(&ext) {
        return Err(BAD_FORMAT);
    }
    if fdl_core::vfs::metadata(p).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        return Err(TOO_BIG);
    }
    let bytes = fdl_core::vfs::read(p).map_err(|_| BAD_DIMS)?;
    let b = image_block_named(assets, &bytes, &ext, p.file_stem().and_then(|s| s.to_str()))?;
    if let (BlockKind::Image { src, .. }, Some((_, changed))) = (&b.kind, fdl_core::vfs::file_times(p)) { let _ = fdl_core::vfs::set_modified(Path::new(src), changed); }
    Ok(b)
}

pub(crate) fn local_image_path(line: &str) -> Option<PathBuf> {
    let p = local_file(line.trim())?;
    is_local_image_file(&p).then_some(p)
}

pub(crate) fn local_file(src: &str) -> Option<PathBuf> {
    if let Some(p) = crate::markdown::file_url(src) { return p.fs_is_absolute().then_some(p) }
    let p = Path::new(src);
    (p.fs_is_absolute() && !src.contains("://")).then(|| p.to_path_buf())
}

pub(crate) fn is_local_image_file(p: &Path) -> bool {
    let ext = p.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
    p.fs_is_absolute() && takes(&ext) && p.fs_is_file()
}

fn remote_name(url: &str) -> String {
    let mut h = rustc_hash::FxHasher::default();
    url.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub fn cached_remote(url: &str) -> Option<PathBuf> {
    Some(Store::assets_dir().join("remote").join(remote_name(url))).filter(|p| p.fs_is_file())
}

pub(crate) fn localize_pasted_images(blocks: &mut Vec<Block>) { localize_images_in(&Store::assets_dir(), blocks) }

pub(crate) fn localize_images_in(assets: &Path, blocks: &mut Vec<Block>) {
    use base64::Engine;
    blocks.retain_mut(|b| {
        localize_images_in(assets, &mut b.children);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                localize_images_in(assets, &mut cell.blocks);
                if cell.blocks.is_empty() && !cell.is_covered() {
                    cell.blocks.push(Block::text(""));
                }
            }
        }
        let BlockKind::Image { src, .. } = &b.kind else { return true };
        let local = if let Some(data) = src.strip_prefix("data:image/") {
            let Some((head, payload)) = data.split_once(',') else { return false };
            let ext = head.split(';').next().unwrap_or_default().replace("jpeg", "jpg");
            let bytes = if head.contains(";base64") || !is_svg_ext(&ext) {
                let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload.trim()) else { return false };
                bytes
            } else {
                fdl_core::paste::percent_decode_str(payload).into_bytes()
            };
            image_block_named(assets, &bytes, &ext, None)
        } else if let Some(file) = local_file(src) {
            image_block_from_file_in(assets, &file)
        } else {
            return true;
        };
        let (old_width, old_caption) = match &b.kind { BlockKind::Image { width, caption, .. } => (*width, caption.clone()), _ => (None, None) };
        match local {
            Ok(n) => {
                b.kind = n.kind;
                if let BlockKind::Image { width, height, caption, .. } = &mut b.kind {
                    if old_width.is_some() { (*width, *height) = (old_width, None); }
                    if old_caption.is_some() { *caption = old_caption; }
                }
                true
            }
            Err(_) => false,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{cap, clipboard_image_data, decode_kept, decode_png, image_block_from_file_in, image_block_named, is_image_name, is_local_image_file, is_svg_text, local_file, local_image_path, localize_images_in, looks_svg, pasted_remote, BAD_DIMS};
    use crate::model::{Block, BlockKind, RichText};
    use gpui::ImageFormat;

    fn img(src: &str) -> Block {
        Block::new(BlockKind::Image { src_kind: "src".into(), src: src.into(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default())
    }

    fn photo(dir: &std::path::Path, w: u32, h: u32) -> std::path::PathBuf {
        let p = dir.join(format!("{w}x{h}.jpg"));
        let im = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8]));
        image::DynamicImage::ImageRgb8(im).save_with_format(&p, image::ImageFormat::Jpeg).unwrap();
        p
    }

    #[test]
    fn exif_orientation_and_camera_thumbnail_handling() {
        use base64::Engine;
        let jpeg = |w: u32, h: u32| {
            let mut out = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
            out.extend([1u8; 64]);
            out.extend([0xFF, 0xC0, 0, 11, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 1, 1, 0x11, 0]);
            for class in [0x00u8, 0x10] { out.extend([0xFF, 0xC4, 0, 20, class, 1]); out.extend([0u8; 15]); out.push(0); }
            out.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
            let blocks = (w.div_ceil(8) * h.div_ceil(8)) as usize;
            out.extend(std::iter::repeat_n(0u8, blocks / 4));
            if !blocks.is_multiple_of(4) { out.push(0xFFu8 >> ((blocks % 4) * 2)); }
            out.extend([0xFF, 0xD9]);
            out
        };
        let with_thumb = |(w, h): (u32, u32), thumb: &[u8], turn: u8| {
            let mut t: Vec<u8> = b"MM\0*".to_vec();
            t.extend(8u32.to_be_bytes());
            t.extend([0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, turn, 0, 0]);
            t.extend(26u32.to_be_bytes());
            t.extend([0, 2, 0x02, 0x01, 0, 4, 0, 0, 0, 1]); t.extend(56u32.to_be_bytes());
            t.extend([0x02, 0x02, 0, 4, 0, 0, 0, 1]); t.extend((thumb.len() as u32).to_be_bytes());
            t.extend(0u32.to_be_bytes());
            t.extend(thumb);
            let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
            out.extend(((t.len() + 8) as u16).to_be_bytes()); out.extend(b"Exif\0\0"); out.extend(&t);
            out.extend(&jpeg(w, h)[2..]);
            out
        };
        let dir = fdl_core::vfs::TestDir::new("camera-thumb");
        let p = dir.join("a.jpg");
        let size = |b: Vec<u8>| { std::fs::write(&p, b).unwrap(); super::camera_thumb(&p).map(|im| (im.width(), im.height())) };
        assert_eq!(size(with_thumb((800, 600), &jpeg(160, 120), 1)), Some((160, 120)));
        assert_eq!(size(with_thumb((800, 600), &jpeg(160, 120), 6)), Some((120, 160)));
        assert_eq!(size(with_thumb((900, 600), &jpeg(160, 120), 1)), None);
        assert_eq!(size(jpeg(800, 600)), None);
        let mut cut = with_thumb((800, 600), &jpeg(160, 120), 1);
        cut.truncate(60);
        assert_eq!(size(cut), None);

        let portrait = base64::engine::general_purpose::STANDARD.decode("/9j/4AAQSkZJRgABAQAAAQABAAD/4QAiRXhpZgAATU0AKgAAAAgAAQESAAMAAAABAAYAAAAAAAD/2wBDAAIBAQEBAQIBAQECAgICAgQDAgICAgUEBAMEBgUGBgYFBgYGBwkIBgcJBwYGCAsICQoKCgoKBggLDAsKDAkKCgr/2wBDAQICAgICAgUDAwUKBwYHCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgoKCgr/wAARCAAEAAgDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD4D+Bf/MU/7Yf+1KKKKn6SX/J6c1/7gf8AqNRP7x8AP+TR5b/3G/8AUiqf/9k=").unwrap();
        assert_eq!((super::orientation_of(&portrait), super::orientation_of(b"\x89PNG\r\n\x1a\n")), (image::metadata::Orientation::Rotate90, image::metadata::Orientation::NoTransforms));
        let path = dir.join("portrait.jpg");
        std::fs::write(&path, &portrait).unwrap();
        assert_eq!(super::shown_dims(&path), Some((4, 8)));
        for cap in [0, 6] {
            let (im, w, h) = super::shrunk(&path, cap).unwrap();
            assert!((w, h) == (4, 8) && im.height() > im.width(), "cap {cap}");
        }
        let shown = super::decode_shown(&path).unwrap().into_rgb8();
        assert_eq!((shown.width(), shown.height()), (4, 8));
        let (top, bottom) = (shown.get_pixel(1, 1), shown.get_pixel(1, 6));
        assert!(top[2] > top[0] && bottom[0] > bottom[2]);
    }

    #[test]
    fn a_picture_that_never_comes_fails_in_time() {
        use std::io::{Read, Write};
        for reply in ["", "HTTP/1.1 503 Busy\r\nRetry-After: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"] {
            let host = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/a.png", host.local_addr().unwrap());
            std::thread::spawn(move || {
                let mut held = vec![];
                for c in host.incoming().flatten() {
                    let mut c = c;
                    let _ = c.read(&mut [0; 1024]);
                    let _ = c.write_all(reply.as_bytes());
                    if reply.is_empty() { held.push(c) }
                }
            });
            let dir = fdl_core::vfs::TestDir::new("omn-fetch");
            let cache = dir.join("cache");
            let start = std::time::Instant::now();
            assert!(!super::fetch(&url, &cache.join("a.png"), &[Some("http://a.b/".into()), None], std::time::Duration::from_millis(350)));
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
            assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0, "no part left");
        }
    }

    #[test]
    fn remote_image_fetch_validation_referers_and_ua() {
        let mut png = vec![];
        image::DynamicImage::new_rgba8(3, 2).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(super::downloaded_picture(&png) && super::downloaded_picture(b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>"));
        assert!(!super::downloaded_picture(b"<html><body>404 Not Found</body></html>"));
        let dir = fdl_core::vfs::TestDir::new("omn-fetch-ip");
        assert!(!super::download_in_process("http://127.0.0.1:9/a.png", &dir.join("c/a"), None));

        let u = "https://www.gndown.com/wp-content/uploads/2025/06/df12507bdd3bb35.png".to_string();
        assert_eq!(super::referers(&u), [Some("https://www.gndown.com/".to_string()), None]);
        super::note_pasted_page(std::slice::from_ref(&u), Some("https://www.gndown.com/14712.html".into()));
        assert_eq!(super::referers(&u), [Some("https://www.gndown.com/14712.html".to_string()), Some("https://www.gndown.com/".to_string()), None]);
        assert_eq!(super::referers("http://a.b:8080?x=1"), [Some("http://a.b:8080/".to_string()), None]);

        let mut quote = Block::text("q");
        quote.children = vec![img("https://f.cn/a?code=1"), img("/tmp/x.png")];
        let blocks = vec![img("http://e.com/b.png"), quote, img("data:image/png;base64,AAAA"), img("https://f.cn/a?code=1")];
        assert_eq!(pasted_remote(&blocks), ["http://e.com/b.png", "https://f.cn/a?code=1"]);

        #[cfg(unix)]
        {
            use fdl_core::vfs::PathExt as _;
            use std::io::{Read, Write};
            std::fs::create_dir_all(&dir).unwrap();
            let body = std::fs::read(photo(&dir, 8, 8)).unwrap();
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let req = String::from_utf8_lossy(&req[..n]).to_ascii_lowercase();
                let _ = tx.send(req.lines().find(|l| l.starts_with("user-agent:")).unwrap_or_default().trim().to_string());
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            });
            let dest = dir.join("out");
            assert!(super::download(&format!("http://127.0.0.1:{port}/x"), &dest, None, std::time::Instant::now() + super::FETCH_FOR));
            assert!(rx.recv().unwrap().starts_with("user-agent: mozilla/5.0") && dest.fs_is_file());
        }
    }

    #[test]
    fn animated_webps_keep_their_frames() {
        let still = |c: [u8; 4]| {
            let mut out = vec![];
            image::codecs::webp::WebPEncoder::new_lossless(&mut out).encode(&c.repeat(40 * 20), 40, 20, image::ExtendedColorType::Rgba8).unwrap();
            out
        };
        let (red, blue) = (still([255, 0, 0, 255]), still([0, 0, 255, 255]));
        let chunk = |name: &[u8; 4], data: &[u8]| { let mut c = name.to_vec(); c.extend((data.len() as u32).to_le_bytes()); c.extend(data); if data.len() % 2 == 1 { c.push(0) } c };
        let u24 = |n: u32| n.to_le_bytes()[..3].to_vec();
        let frame = |f: &[u8], ms: u32| chunk(b"ANMF", &[u24(0), u24(0), u24(39), u24(19), u24(ms), vec![0], f[12..].to_vec()].concat());
        let body = [b"WEBP".to_vec(), chunk(b"VP8X", &[vec![0x12, 0, 0, 0], u24(39), u24(19)].concat()), chunk(b"ANIM", &[0; 6]), frame(&red, 80), frame(&blue, 200)].concat();
        let dir = fdl_core::vfs::TestDir::new("omn-webp");
        let (moving, one) = (dir.join("a.webp"), dir.join("b.webp"));
        std::fs::write(&moving, chunk(b"RIFF", &body)).unwrap();
        std::fs::write(&one, &red).unwrap();
        for (cap, w) in [(0, 40), (10, 10)] {
            let im = decode_kept(&moving, cap).unwrap();
            assert_eq!((im.frame_count(), im.size(0).width.0), (2, w), "cap {cap}");
            assert_eq!([0, 1].map(|i| im.delay(i).numer_denom_ms().0 / im.delay(i).numer_denom_ms().1), [80, 200]);
            for (i, want) in [[0u8, 0, 255, 255], [255, 0, 0, 255]].iter().enumerate() { assert!(im.as_bytes(i).unwrap()[..4].iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 1), "frame {i}"); }
        }
        assert_eq!(decode_kept(&one, 0).unwrap().frame_count(), 1);
    }

    #[test]
    fn svg_pictures_come_in_as_sharp_pngs() {
        use base64::Engine;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60"><rect width="120" height="60" fill="#3b82f6"/><circle cx="30" cy="30" r="20" fill="#fff"/></svg>"##;
        let dir = fdl_core::vfs::TestDir::new("omn-svg");
        let assets = dir.join(".assets");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("logo.svg");
        std::fs::write(&file, svg).unwrap();
        assert!(is_local_image_file(&file) && is_image_name(&file));
        let check = |b: &Block| {
            let BlockKind::Image { src, width, .. } = &b.kind else { panic!("not a picture") };
            assert!(src.ends_with(".png") && *width == Some(120.), "{src}");
            assert_eq!(image::image_dimensions(src).unwrap(), (512, 256));
            let px = image::open(src).unwrap().to_rgba8();
            assert_eq!((px.get_pixel(2, 2).0, px.get_pixel(128, 128).0), ([0x3b, 0x82, 0xf6, 255], [255, 255, 255, 255]));
        };
        check(&image_block_from_file_in(&assets, &file).unwrap());
        let percent = svg.replace('<', "%3C").replace('>', "%3E").replace('#', "%23").replace('"', "'");
        let b64 = base64::engine::general_purpose::STANDARD.encode(svg);
        for src in [format!("data:image/svg+xml,{percent}"), format!("data:image/svg+xml;utf8,{svg}").replace('#', "%23"), format!("data:image/svg+xml;base64,{b64}")] {
            let mut blocks = vec![img(&src)];
            localize_images_in(&assets, &mut blocks);
            assert_eq!(blocks.len(), 1);
            check(&blocks[0]);
        }
        assert!(is_svg_text(&format!("<?xml version=\"1.0\"?>\n{svg}\n")) && !is_svg_text("<svg> is how a picture starts"));
        check(&image_block_named(&assets, svg.as_bytes(), "svg", None).unwrap());
        assert!(looks_svg(format!("<?xml version=\"1.0\"?><!-- x -->{svg}").as_bytes()) && !looks_svg(b"\x89PNG"));
        assert!(image_block_named(&assets, br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#, "svg", None).is_err());
    }

    #[test]
    fn streaming_png_and_capped_decode_fidelity() {
        assert_eq!((cap(0.), cap(1.), cap(386.), cap(1380.), cap(2017.), cap(9000.)), (0, 128, 512, 1536, 2048, 0));
        let dir = fdl_core::vfs::TestDir::new("qmd-pic");
        fdl_core::vfs::create_dir_all(&dir).unwrap();
        let p = photo(&dir, 2016, 1512);
        for (c, long) in [(1024, 1008), (512, 504), (384, 384)] {
            let im = decode_kept(&p, c).unwrap();
            let s = im.size(0);
            assert_eq!(s.width.0 as u32, long, "cap {c}");
            assert!(s.width.0 as u32 <= c && s.width.0 as f32 >= c as f32 * 0.85);
            let h = im.hollow().unwrap();
            assert!(h.is_hollow() && h.id == im.id && h.size(0) == s && h.as_bytes(0).is_none());
        }
        assert_eq!(decode_kept(&p, 0).unwrap().size(0).width.0, 2016);

        let px = |x: u32, y: u32| image::Rgba([(x * 255 / 1499) as u8, (y * 255 / 599) as u8, ((x + y) % 256) as u8, (255 - y * 255 / 599) as u8]);
        let rgba = image::RgbaImage::from_fn(1500, 600, px);
        let opaque = image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
        let gray = image::DynamicImage::ImageRgba8(rgba.clone()).to_luma8();
        let cases: [(&str, image::DynamicImage); 3] = [("rgba", rgba.into()), ("rgb", opaque.into()), ("gray", gray.into())];
        for (name, im) in cases {
            let pp = dir.join(format!("{name}.png"));
            im.save(&pp).unwrap();
            let (got, w, h) = decode_png(&pp, 512).unwrap();
            assert_eq!((w, h, got.width(), got.height()), (1500, 600, 512, 205), "{name}");
            let want = im.thumbnail_exact(512, 205).into_rgba8();
            let got = got.into_rgba8();
            for (x, y) in [(10, 10), (250, 100), (500, 200), (150, 40)] {
                let (a, b) = (got.get_pixel(x, y).0, want.get_pixel(x, y).0);
                assert!((0..4).all(|c| (a[c] as i32 - b[c] as i32).abs() <= 4 || (c < 3 && a[3] < 8)), "{name} at {x},{y}: {a:?} vs {b:?}");
            }
            assert_eq!(decode_kept(&pp, 512).unwrap().size(0).width.0, 512);
        }
        assert!(decode_png(&dir.join("rgb.png"), 4096).is_none() && decode_png(&dir.join("missing.png"), 512).is_none());
    }

    #[test]
    fn clipboard_and_local_image_path_safety() {
        let pixels = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 80, 255, 128]).unwrap();
        let mut tiff = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(pixels.clone()).write_to(&mut tiff, image::ImageFormat::Tiff).unwrap();
        let tiff_img = gpui::Image::from_bytes(ImageFormat::Tiff, tiff.into_inner());
        let (png, ext) = clipboard_image_data(&tiff_img).unwrap();
        assert_eq!(ext, "png");
        assert_eq!(image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().into_rgba8(), pixels);
        assert_eq!(clipboard_image_data(&gpui::Image::from_bytes(ImageFormat::Tiff, b"broken tiff".to_vec())).unwrap_err(), BAD_DIMS);
        let gif = gpui::Image::from_bytes(ImageFormat::Gif, b"GIF89a".to_vec());
        let (gbytes, gext) = clipboard_image_data(&gif).unwrap();
        assert!(gext == "gif" && matches!(gbytes, std::borrow::Cow::Borrowed(_)) && *gbytes == gif.bytes);

        assert_eq!((super::cut_middle("abcdef", 6), super::cut_middle("media/0123456789.png", 9), super::cut_middle("日本語のファイル名", 4)), ("abcdef".into(), "media….png".into(), "日本…ル名".into()));
        let dir = fdl_core::vfs::TestDir::new("fdl-imgpath");
        std::fs::create_dir_all(dir.join("media")).unwrap();
        assert_eq!(super::nearest_dir(&dir.join("media").join("gone").join("x.png")), Some(dir.join("media")));
        let shot = dir.join("shot.png");
        std::fs::write(&shot, b"not decoded").unwrap();
        let shown = shot.display().to_string();
        assert_eq!(local_image_path(&shown).as_deref(), Some(shot.as_path()));
        assert_eq!(local_image_path(&format!("  file://{shown}  ")).as_deref(), Some(shot.as_path()));
        for bad in [dir.join("gone.png").display().to_string(), dir.join("notes.txt").display().to_string(), "shot.png".into(), "https://example.com/a.png".into()] {
            assert_eq!(local_image_path(&bad), None, "{bad}");
        }

        let here = std::env::temp_dir().join("pic.png");
        assert_eq!(local_file(&here.to_string_lossy()), Some(here));
        for no in ["https://e.com/a.png", "data:image/png;base64,AAAA", "pics/a.png", "./a.png", "..\\a.png"] { assert_eq!(local_file(no), None, "{no}"); }
        #[cfg(unix)]
        assert_eq!(local_file("file:///tmp/a%20b.png"), Some(std::path::PathBuf::from("/tmp/a b.png")));
        let pic = dir.join("fig 1.png");
        std::fs::write(&pic, b"png").unwrap();
        let url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, pic.to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        assert_eq!(local_file(&format!("{url}?lastModify=1795682442")).map(|p| p.to_string_lossy().replace('\\', "/")), Some(pic.to_string_lossy().replace('\\', "/")));
        assert_eq!(local_file(&format!("{url}#x")).map(|p| p.to_string_lossy().replace('\\', "/")), Some(pic.to_string_lossy().replace('\\', "/")));
        #[cfg(windows)]
        for (src, want) in [(r"C:\Users\a\pic.png", r"C:\Users\a\pic.png"), ("C:/Users/a/pic.png", "C:/Users/a/pic.png"), (r"\\server\share\pic.png", r"\\server\share\pic.png"), ("file:///C:/Users/a%20b/pic.png", "C:/Users/a b/pic.png")] {
            assert_eq!(local_file(src), Some(std::path::PathBuf::from(want)), "{src}");
        }
    }

    #[test]
    fn annotate_vault_root_and_source_guard() {
        let dir = fdl_core::vfs::TestDir::new("ann-vault-root");
        let active = dir.join("library");
        let lib_img = active.join(".assets").join("a.png");
        std::fs::create_dir_all(lib_img.parent().unwrap()).unwrap();
        std::fs::write(&lib_img, b"png").unwrap();
        assert_eq!(
            super::resolve_annotate_vault_root(None, &lib_img, active.clone()),
            active
        );

        let ext_vault = dir.join("ext-vault");
        let sub_doc = ext_vault.join("notes").join("sub");
        let ext_img = ext_vault.join("assets").join("fig.png");
        std::fs::create_dir_all(ext_vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(&sub_doc).unwrap();
        std::fs::create_dir_all(ext_img.parent().unwrap()).unwrap();
        std::fs::write(&ext_img, b"png").unwrap();
        assert_eq!(
            super::resolve_annotate_vault_root(Some(&sub_doc), &ext_img, active.clone()),
            ext_vault
        );

        let plain = dir.join("plain-folder");
        let plain_sub = plain.join("chapter");
        let plain_img = plain.join("img").join("shot.png");
        std::fs::create_dir_all(&plain_sub).unwrap();
        std::fs::create_dir_all(plain_img.parent().unwrap()).unwrap();
        std::fs::write(&plain_img, b"png").unwrap();
        assert_eq!(
            super::resolve_annotate_vault_root(Some(&plain_sub), &plain_img, active.clone()),
            plain
        );

        let standalone_dir = dir.join("standalone");
        let standalone_img = standalone_dir.join("solo.png");
        std::fs::create_dir_all(&standalone_dir).unwrap();
        std::fs::write(&standalone_img, b"png").unwrap();
        assert_eq!(
            super::resolve_annotate_vault_root(Some(&plain_sub), &standalone_img, active),
            standalone_dir
        );

        assert!(super::is_annotatable_src(".assets/a.png", false, true));
        assert!(!super::is_annotatable_src(".assets/a.png", true, true));
        assert!(!super::is_annotatable_src(".assets/a.png", false, false));
        assert!(!super::is_annotatable_src("https://example.com/a.png", false, true));
        assert!(!super::is_annotatable_src("http://example.com/a.png", false, true));
    }

    #[test]
    fn annotation_pipeline_works_for_standalone_and_image_row_items() {
        use crate::editor::core::Core;
        use crate::editor::image_annotate::{AnnotatorState, SaveExecution, SaveMode, execute_save_mode};
        use crate::model::{Document, ImageItem, ImageRow};
        use fdl_core::image_annotate::{AnnotationItem, NormPoint, RgbaColor};

        let dir = fdl_core::vfs::TestDir::new("omn-wave3-annotate");
        let assets = dir.join(".assets");
        std::fs::create_dir_all(&assets).unwrap();
        let solo_png = photo(&assets, 32, 32);
        let row_png = assets.join("row-item.png");
        std::fs::copy(&solo_png, &row_png).unwrap();
        let doc_path = dir.join("Note.md");
        std::fs::write(&doc_path, "# Note\n").unwrap();

        let solo_blk = ImageItem::new(solo_png.to_string_lossy().as_ref()).into_block();
        let solo_id = solo_blk.id;
        let row_blk = Block::image_row(
            ImageRow::new(
                vec![
                    ImageItem::new(row_png.to_string_lossy().as_ref()),
                    ImageItem::new(solo_png.to_string_lossy().as_ref()),
                ],
                vec![0.5, 0.5],
            )
            .unwrap(),
        );
        let row_child_id = row_blk.children[0].children[0].id;
        let mut core = Core::new(Document { blocks: vec![solo_blk, row_blk], ..Default::default() });

        let mut lb_ids = vec![];
        core.doc.for_each_block(&mut |b: &Block| {
            if matches!(b.kind, BlockKind::Image { .. }) {
                lb_ids.push(b.id);
            }
        });
        assert!(lb_ids.contains(&solo_id) && lb_ids.contains(&row_child_id));

        for (bid, path) in [(solo_id, solo_png.clone()), (row_child_id, row_png.clone())] {
            let mut ann = AnnotatorState::new(bid, path.clone(), None, dir.path().to_path_buf(), None);
            assert_eq!(ann.block_id, bid);
            ann.session.push_item(AnnotationItem::Rect {
                start: NormPoint::new(0.1, 0.1),
                end: NormPoint::new(0.8, 0.8),
                color: RgbaColor::RED,
                width: 3.,
                filled: false,
            });
            ann.open_save_modal();
            let scan = ann.save_modal.as_ref().unwrap().scan.clone();
            let res = execute_save_mode(
                SaveMode::CurrentRef,
                dir.path(),
                &path,
                None,
                None,
                &scan,
                &ann.session.doc,
            );
            let SaveExecution::OverwroteCurrent { new_path, .. } = res else {
                panic!("expected OverwroteCurrent, got {res:?}");
            };
            assert!(new_path.exists());
            if let Some(BlockKind::Image { src, .. }) = core.block_mut(bid).map(|b| &mut b.kind) {
                *src = new_path.to_string_lossy().into_owned();
            }
        }
        let _ = doc_path;
        assert!(core.doc.blocks[1].as_image_row().is_some());
    }
}
