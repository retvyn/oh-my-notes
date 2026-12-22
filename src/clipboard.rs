#[derive(Clone, Default)]
pub struct FakeClipboard {
    pub html: Option<String>,
    pub text: String,
    pub images: Vec<gpui::Image>,
}

pub static FAKE_CLIPBOARD: std::sync::Mutex<Option<FakeClipboard>> = std::sync::Mutex::new(None);

pub fn write_text(text: String, cx: &mut gpui::App) {
    match FAKE_CLIPBOARD.lock().unwrap().as_mut() {
        Some(f) => *f = FakeClipboard { text, ..Default::default() },
        None => cx.write_to_clipboard(gpui::ClipboardItem::new_string(text)),
    }
}

#[cfg(target_os = "macos")]
pub fn clipboard_html(_item: Option<&gpui::ClipboardItem>) -> Option<String> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let pb: *mut Object = msg_send![class!(NSPasteboard), generalPasteboard];
        ["public.html", "Apple HTML pasteboard type"].into_iter().find_map(|t| {
            let ty: *mut Object = msg_send![class!(NSString), alloc];
            let ty: *mut Object = msg_send![ty,
                initWithBytes: t.as_ptr()
                length: t.len()
                encoding: 4usize];
            let s: *mut Object = msg_send![pb, stringForType: ty];
            let _: () = msg_send![ty, release];
            if s.is_null() {
                return None;
            }
            let p: *const std::os::raw::c_char = msg_send![s, UTF8String];
            (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()).filter(|h| !h.trim().is_empty())
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_html(item: Option<&gpui::ClipboardItem>) -> Option<String> {
    let html = item?.entries().iter().find_map(|e| match e {
        gpui::ClipboardEntry::String(s) => s.html.as_deref(),
        _ => None,
    })?;
    Some(fdl_core::clip_html::cf_html_page(html)).filter(|h| !h.trim().is_empty())
}

#[cfg(target_os = "macos")]
pub fn clipboard_source_url(_item: Option<&gpui::ClipboardItem>) -> Option<String> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    let t = "org.chromium.source-url";
    unsafe {
        let pb: *mut Object = msg_send![class!(NSPasteboard), generalPasteboard];
        let ty: *mut Object = msg_send![class!(NSString), alloc];
        let ty: *mut Object = msg_send![ty, initWithBytes: t.as_ptr() length: t.len() encoding: 4usize];
        let s: *mut Object = msg_send![pb, stringForType: ty];
        let _: () = msg_send![ty, release];
        if s.is_null() { return None }
        let p: *const std::os::raw::c_char = msg_send![s, UTF8String];
        if p.is_null() { return None }
        web_page(&std::ffi::CStr::from_ptr(p).to_string_lossy())
    }
}

#[cfg(not(target_os = "macos"))]
pub fn clipboard_source_url(item: Option<&gpui::ClipboardItem>) -> Option<String> {
    let html = item?.entries().iter().find_map(|e| match e {
        gpui::ClipboardEntry::String(s) => s.html.as_deref(),
        _ => None,
    })?;
    fdl_core::clip_html::cf_html_source(html).as_deref().and_then(web_page)
}

fn web_page(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('\0');
    (s.starts_with("http://") || s.starts_with("https://")).then(|| s.to_string())
}

pub fn copied_in(text: String, xml: String, blocks: &[fdl_core::model::Block], doc_dir: Option<&std::path::Path>) -> gpui::ClipboardItem {
    use fdl_core::clip_html::{CLIPBOARD_IMAGE_LIMIT, blocks_to_html, cf_html, html_page, picture_only_with};
    use fdl_core::vfs::PathExt as _;
    let dir = crate::store::Store::active_dir();
    let resolve = |src: &str| -> Option<Vec<u8>> {
        let read = |p: std::path::PathBuf| crate::store::read_bounded(&p, CLIPBOARD_IMAGE_LIMIT).ok();
        if src.starts_with("http://") || src.starts_with("https://") {
            return crate::editor::image::cached_remote(src).and_then(read);
        }
        if let Some(d) = doc_dir
            && let Some(p) = fdl_core::store::export_path_in(d, src)
            && let Some(b) = read(p)
        {
            return Some(b);
        }
        fdl_core::store::export_path_in(&dir, src)
            .and_then(read)
            .or_else(|| crate::store::image_path(src).filter(|p| p.fs_is_file()).and_then(read))
    };
    if let Some((bytes, mime)) = picture_only_with(blocks, resolve) {
        let format = match mime {
            "image/png" => gpui::ImageFormat::Png,
            "image/jpeg" => gpui::ImageFormat::Jpeg,
            "image/gif" => gpui::ImageFormat::Gif,
            "image/webp" => gpui::ImageFormat::Webp,
            _ => gpui::ImageFormat::Bmp,
        };
        let s = gpui::ClipboardString::new(String::new()).with_json_metadata(xml);
        let entries = vec![gpui::ClipboardEntry::String(s), gpui::ClipboardEntry::Image(gpui::Image::from_bytes(format, bytes))];
        return gpui::ClipboardItem { entries };
    }
    let s = gpui::ClipboardString::new(text).with_json_metadata(xml);
    let html = blocks_to_html(blocks, &dir);
    let html = if cfg!(target_os = "windows") { cf_html(&html) } else { html_page(&html) };
    let entries = vec![gpui::ClipboardEntry::String(s.with_html(html))];
    gpui::ClipboardItem { entries }
}

#[cfg(test)]
mod tests {
    use super::copied_in;
    use fdl_core::model::{Block, BlockKind};

    #[test]
    fn copied_in_resolves_doc_relative_and_data_uri_images() {
        let dir = fdl_core::vfs::TestDir::new("ohmynotes-clip-doc");
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/pic.png"), b"\x89PNG\r\n\x1a\npayload").unwrap();
        let img = |src: &str| Block::new(
            BlockKind::Image { src_kind: "src".into(), src: src.into(), width: None, height: None, caption: None, crop: None, share: None },
            Default::default(),
        );
        let item = copied_in("caption".into(), "<image caption=\"caption\"/>".into(), &[img("img/pic.png")], Some(&dir));
        assert_eq!(item.entries().len(), 2);
        assert!(matches!(item.entries()[0], gpui::ClipboardEntry::String(ref s) if s.text().is_empty() && s.metadata_json::<String>().as_deref() == Some("<image caption=\"caption\"/>")));
        assert!(matches!(item.entries()[1], gpui::ClipboardEntry::Image(ref i) if i.format == gpui::ImageFormat::Png));
        let data_item = copied_in(String::new(), "<image/>".into(), &[img("data:image/png;base64,iVBORw0KGgpyZXN0")], None);
        assert_eq!(data_item.entries().len(), 2);
        assert!(matches!(data_item.entries()[1], gpui::ClipboardEntry::Image(ref i) if i.format == gpui::ImageFormat::Png));
        let mixed = copied_in("hi".into(), "<p>hi</p>".into(), &[img("img/pic.png"), Block::text("hi")], Some(&dir));
        assert_eq!(mixed.entries().len(), 1);
    }

    #[test]
    fn copied_big_photo_is_still_the_picture() {
        let dir = fdl_core::vfs::TestDir::new("ohmynotes-clip-big");
        let assets = dir.join(".assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(36 * 1024 * 1024, 0);
        std::fs::write(assets.join("big.png"), &png).unwrap();
        let img = Block::new(
            BlockKind::Image { src_kind: "src".into(), src: ".assets/big.png".into(), width: None, height: None, caption: None, crop: None, share: None },
            Default::default(),
        );
        let item = copied_in(String::new(), "<document/>".into(), &[img], Some(&dir));
        assert_eq!(item.entries().len(), 2);
        assert!(matches!(item.entries()[1], gpui::ClipboardEntry::Image(ref i) if i.bytes().len() == png.len()));
    }
}
