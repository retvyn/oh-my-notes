use crate::board::export_svg::{SvgExportOpts, export_to_svg};
use crate::board::json::{serialize_as_json, serialize_scene};
use crate::board::restore::{ExportedAppState, RestoreOpts, load_file, load_scene};
use crate::board::text_measure::{Font, Measure};
use crate::board::types::{Element, FileData};
use std::collections::BTreeMap;

pub const DEFAULT_HEIGHT: f32 = 360.;
pub const FILE_SOURCE: &str = "https://github.com/retvyn/oh-my-notes";

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub elements: Vec<Element>,
    pub files: BTreeMap<String, FileData>,
    pub app: ExportedAppState,
    pub height: f32,
}

impl Default for Board {
    fn default() -> Self { Board { elements: vec![], files: BTreeMap::new(), app: ExportedAppState::default(), height: DEFAULT_HEIGHT } }
}

impl Board {
    fn new(elements: Vec<Element>, files: BTreeMap<String, FileData>, app: ExportedAppState, height: f32) -> Board {
        Board { elements: elements.into_iter().filter(|e| !e.is_deleted).collect(), files, app, height }
    }

    pub fn from_scene(json: &str, height: f32) -> Option<Board> {
        let d = load_scene(json, &RestoreOpts::load()).ok()?;
        Some(Board::new(d.elements, d.files, d.app_state, height))
    }

    pub fn scene_json(&self) -> String { serialize_scene(&self.elements, &self.files, &self.app) }

    pub fn from_file(json: &str) -> anyhow::Result<Board> {
        let d = load_file(json, &RestoreOpts::load()).map_err(anyhow::Error::msg)?;
        Ok(Board::new(d.elements, d.files, d.app_state, DEFAULT_HEIGHT))
    }

    pub fn file_json(&self) -> String { serialize_as_json(&self.elements, &self.app, &self.files, FILE_SOURCE) + "\n" }

    pub fn version(&self) -> u64 {
        self.elements.iter().fold(self.elements.len() as u64, |n, e| n.wrapping_mul(31).wrapping_add(e.version as u64 ^ e.version_nonce as u64))
    }

    pub fn plain_text(&self) -> String {
        let mut out: Vec<&str> = vec![];
        for e in &self.elements {
            if let Some(t) = e.text() && !t.original_text.trim().is_empty() { out.push(&t.original_text); }
            if let Some(n) = e.frame_name().filter(|n| !n.trim().is_empty()) { out.push(n); }
        }
        out.join("\n")
    }

    pub fn svg(&self, m: &dyn Measure, href: &dyn Fn(&FileData) -> Option<String>) -> String {
        let opts = SvgExportOpts { background: self.app.view_background_color.clone(), image_href: Some(href), ..Default::default() };
        export_to_svg(&self.elements, &self.files, m, &opts)
    }

    pub fn export_svg(&self, m: &dyn Measure, o: &ImageExport) -> String {
        let opts = SvgExportOpts { background: self.app.view_background_color.clone(), paint_background: o.background, dark: o.dark, exporting_frame: o.frame.clone(), scale: o.scale, ..Default::default() };
        let svg = export_to_svg(&self.elements, &self.files, m, &opts);
        if !o.embed_scene { return svg; }
        svg.replacen("<metadata></metadata>", &format!("<metadata>{}</metadata>", crate::board::encode::encode_svg_base64_payload(&self.file_json())), 1)
    }

    pub fn svg_in(&self, root: &std::path::Path) -> String { self.svg(&ApproxMeasure, &|f| data_url_in(root, f)) }

    pub fn with_inline_files(&self, root: &std::path::Path, keep_path: bool) -> Board {
        let mut out = self.clone();
        for f in out.files.values_mut() {
            if f.data_url.is_none() && let Some(u) = data_url_in(root, f) {
                f.data_url = Some(u);
                if !keep_path { f.path = None; }
            }
        }
        out
    }

    pub fn file_json_in(&self, root: &std::path::Path) -> String { self.with_inline_files(root, false).file_json() }

    pub fn from_clipboard(text: &str) -> Option<Board> {
        use crate::board::consts::{EXPORT_DATA_TYPE_CLIPBOARD, EXPORT_DATA_TYPE_EXCALIDRAW};
        let t = text.trim();
        if !t.starts_with('{') { return None; }
        let v: serde_json::Value = serde_json::from_str(t).ok()?;
        let ty = v.get("type").and_then(serde_json::Value::as_str)?;
        if v.get("elements").is_none_or(|e| !e.is_array()) { return None; }
        let opts = RestoreOpts::load();
        let (elements, app) = match ty {
            EXPORT_DATA_TYPE_EXCALIDRAW => (crate::board::restore::restore_elements(v.get("elements"), None, &opts), crate::board::restore::restore_app_state(v.get("appState"), None)),
            EXPORT_DATA_TYPE_CLIPBOARD => (crate::board::restore::restore_elements(v.get("elements"), None, &opts), ExportedAppState::default()),
            _ => return None,
        };
        let b = Board::new(elements, crate::board::restore::restore_files(v.get("files")), app, DEFAULT_HEIGHT);
        (!b.elements.is_empty()).then_some(b)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageExport {
    pub background: bool,
    pub dark: bool,
    pub embed_scene: bool,
    pub scale: f64,
    pub frame: Option<String>,
}

impl Default for ImageExport {
    fn default() -> Self { ImageExport { background: true, dark: false, embed_scene: false, scale: 1., frame: None } }
}

pub fn data_url_in(root: &std::path::Path, f: &FileData) -> Option<String> {
    use base64::Engine;
    if let Some(u) = &f.data_url { return Some(u.clone()); }
    let p = crate::store::export_path_in(root, f.path.as_deref()?)?;
    let bytes = crate::store::read_bounded(&p, crate::store::EXPORT_FILE_LIMIT).ok()?;
    Some(format!("data:{};base64,{}", f.mime_type, base64::engine::general_purpose::STANDARD.encode(bytes)))
}

pub fn data_url_bytes(url: &str) -> Option<(Vec<u8>, &'static str)> {
    use base64::Engine;
    let (head, b64) = url.strip_prefix("data:")?.split_once(";base64,")?;
    let ext = match head.split(';').next()?.trim().to_ascii_lowercase().as_str() {
        "image/png" => "png", "image/jpeg" | "image/jpg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/svg+xml" => "svg", _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    Some((bytes, ext))
}

pub fn parse_file(text: &str, title: &str) -> anyhow::Result<crate::model::Document> {
    let bd = if text.trim().is_empty() { Board::default() } else { Board::from_file(text)? };
    Ok(file_doc(bd, title))
}

pub fn file_doc(bd: Board, title: &str) -> crate::model::Document {
    use crate::model::*;
    Document { title: RichText::plain(title), blocks: vec![Block::new(BlockKind::Board(std::sync::Arc::new(bd)), RichText::default())], ..Default::default() }
}

pub fn board_of(doc: &crate::model::Document) -> Option<&Board> {
    doc.blocks.iter().find_map(|b| if let crate::model::BlockKind::Board(bd) = &b.kind { Some(&**bd) } else { None })
}

pub fn write_file(doc: &crate::model::Document) -> String { board_of(doc).cloned().unwrap_or_default().file_json() }

pub struct ApproxMeasure;
impl Measure for ApproxMeasure {
    fn line_width(&self, text: &str, font: Font) -> f64 {
        text.chars().map(|c| if unicode_width::UnicodeWidthChar::width(c).unwrap_or(1) >= 2 { 1. } else { 0.55 }).sum::<f64>() * font.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE: &str = include_str!("../tests/fixtures/board/all-elements.excalidraw");

    #[test]
    fn file_and_scene_forms_round_trip() {
        let b = Board::from_file(FIXTURE).unwrap();
        assert!(!b.elements.is_empty());
        assert_eq!(Board::from_file(&b.file_json()).unwrap(), b);
        let s = Board::from_scene(&b.scene_json(), 300.).unwrap();
        assert_eq!((&s.elements, &s.files, s.height), (&b.elements, &b.files, 300.));
        assert_eq!(s.scene_json(), b.scene_json());
        let text = b.plain_text();
        assert!(text.contains("Hello world") && text.contains("Group A"), "{text}");
        assert!(Board::from_scene("[1]", 1.).is_none() && Board::from_scene("nope", 1.).is_none());
        assert!(b.svg_in(std::path::Path::new("/nonexistent")).starts_with("<svg"));
    }
}
