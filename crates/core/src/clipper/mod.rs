pub mod extract;
#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub mod fetch;
pub mod url;

use crate::model::Document;
use crate::store::Store;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipMode {
    #[default]
    Article,
    FullPage,
    Bookmark,
}

impl ClipMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ClipMode::Article => "article",
            ClipMode::FullPage => "full",
            ClipMode::Bookmark => "bookmark",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "article" => Some(ClipMode::Article),
            "full" | "fullpage" | "full-page" | "selection" => Some(ClipMode::FullPage),
            "bookmark" => Some(ClipMode::Bookmark),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClipOptions {
    pub mode: ClipMode,
    pub title_override: Option<String>,
    pub tags: Vec<String>,
    pub localize_images: bool,
    pub allow_private: bool,
}

impl Default for ClipOptions {
    fn default() -> Self {
        Self {
            mode: ClipMode::Article,
            title_override: None,
            tags: Vec::new(),
            localize_images: true,
            allow_private: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipMeta {
    pub title: String,
    pub author: Option<String>,
    pub site_name: Option<String>,
    pub published: Option<String>,
    pub excerpt: Option<String>,
    pub canonical_url: String,
    pub lead_image: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageReport {
    pub saved: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[derive(Clone, Debug)]
pub struct ClippedNote {
    pub doc: Document,
    pub meta: ClipMeta,
    pub final_url: String,
    pub mode: ClipMode,
    pub images: ImageReport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipError {
    InvalidUrl(String),
    BlockedUrl(String),
    Network(String),
    HttpStatus(u16, String),
    UnsupportedContent(String),
    TooLarge(u64),
    Cancelled,
}

impl std::fmt::Display for ClipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClipError::InvalidUrl(m) => write!(f, "invalid URL: {m}"),
            ClipError::BlockedUrl(m) => write!(f, "blocked URL: {m}"),
            ClipError::Network(m) => write!(f, "network error: {m}"),
            ClipError::HttpStatus(code, url) => write!(f, "HTTP {code} for {url}"),
            ClipError::UnsupportedContent(ct) => write!(f, "unsupported content type: {ct}"),
            ClipError::TooLarge(limit) => write!(f, "page exceeds {} MB limit", limit / (1024 * 1024)),
            ClipError::Cancelled => write!(f, "clip cancelled"),
        }
    }
}

impl std::error::Error for ClipError {}

pub fn clip_html(html: &str, base_url: &str, opts: &ClipOptions) -> Result<ClippedNote, ClipError> {
    let parsed = url::parse_http_url(base_url).map_err(ClipError::InvalidUrl)?;
    let final_url = parsed.to_url();
    let (doc, meta) = extract::extract_document(html, &final_url, opts, crate::time::now());
    Ok(ClippedNote {
        doc,
        meta,
        final_url,
        mode: opts.mode,
        images: ImageReport::default(),
    })
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn clip_url(raw_url: &str, opts: &ClipOptions, cancel: Option<&std::sync::atomic::AtomicBool>) -> Result<ClippedNote, ClipError> {
    let page = fetch::fetch_html_page(raw_url, opts.allow_private, cancel)?;
    let (doc, meta) = extract::extract_document(&page.html, &page.final_url, opts, crate::time::now());
    Ok(ClippedNote {
        doc,
        meta,
        final_url: page.final_url,
        mode: opts.mode,
        images: ImageReport::default(),
    })
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn localize_clipped_images(
    note: &mut ClippedNote,
    vault_root: &std::path::Path,
    opts: &ClipOptions,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> ImageReport {
    if !opts.localize_images {
        return ImageReport::default();
    }
    let report = fetch::localize_images(&mut note.doc.blocks, &note.final_url, vault_root, opts.allow_private, cancel);
    note.images = report;
    report
}

pub fn save_clipped_note(store: &mut Store, doc: &Document, parent: Option<&str>, markdown: bool) -> anyhow::Result<String> {
    if markdown {
        store.create_markdown_in(doc, "", parent)
    } else {
        store.create_from_in(doc, parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_clipped_note_as_markdown_and_docxml_with_props() {
        let dir = crate::vfs::TestDir::new("clip-save");
        let mut store = Store::open_at(dir.join("lib")).unwrap();
        let html = "<html><head><title>Clip Saved</title><meta name=\"author\" content=\"Grace\"></head><body><article><p>Body text with sufficient length to be extracted into a note.</p></article></body></html>";
        let note = clip_html(html, "https://example.com/grace", &ClipOptions { tags: vec!["web".into()], ..Default::default() }).unwrap();

        let md_id = save_clipped_note(&mut store, &note.doc, None, true).unwrap();
        let md_text = std::fs::read_to_string(store.file_path(&md_id).unwrap()).unwrap();
        assert!(md_text.starts_with("---\nsource: https://example.com/grace\n"), "{md_text}");
        assert!(md_text.contains("author: Grace\n") && md_text.contains("  - web\n"), "{md_text}");

        let xml_id = save_clipped_note(&mut store, &note.doc, None, false).unwrap();
        let xml_text = std::fs::read_to_string(store.file_path(&xml_id).unwrap()).unwrap();
        assert!(xml_text.contains("<properties>") && xml_text.contains("name=\"source\""), "{xml_text}");
        let loaded = store.load(&xml_id).unwrap();
        assert_eq!(loaded.title.text, "Clip Saved");
        assert!(loaded.props.as_deref().is_some_and(|p| p.contains("https://example.com/grace")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
