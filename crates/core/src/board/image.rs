use super::app_state::AppState;
use super::bounds::get_common_bounds;
use super::mutate::new_element_with;
use super::new_element::{ElementOpts, new_image_element};
use super::types::Element;
use super::utils::get_grid_point;

pub mod mime {
    pub const TEXT: &str = "text/plain";
    pub const JSON: &str = "application/json";
    pub const EXCALIDRAW: &str = "application/vnd.excalidraw+json";
    pub const EXCALIDRAW_CLIPBOARD: &str = "application/vnd.excalidraw.clipboard+json";
    pub const EXCALIDRAWLIB: &str = "application/vnd.excalidrawlib+json";
    pub const BINARY: &str = "application/octet-stream";
    pub const SVG: &str = "image/svg+xml";
    pub const PNG: &str = "image/png";
    pub const JPG: &str = "image/jpeg";
    pub const GIF: &str = "image/gif";
    pub const WEBP: &str = "image/webp";
    pub const BMP: &str = "image/bmp";
    pub const ICO: &str = "image/x-icon";
    pub const AVIF: &str = "image/avif";
    pub const JFIF: &str = "image/jfif";
}

pub const IMAGE_MIME_TYPES: [&str; 9] = [mime::SVG, mime::PNG, mime::JPG, mime::GIF, mime::WEBP, mime::BMP, mime::ICO, mime::AVIF, mime::JFIF];

pub fn is_supported_image_file_type(t: &str) -> bool { IMAGE_MIME_TYPES.contains(&t) }

pub fn get_mime_type(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.ends_with(".excalidraw") || n.ends_with(".json") { mime::JSON }
    else if n.ends_with(".png") { mime::PNG }
    else if n.ends_with(".jpg") || n.ends_with(".jpeg") { mime::JPG }
    else if n.ends_with(".svg") { mime::SVG }
    else if n.ends_with(".excalidrawlib") { mime::EXCALIDRAWLIB }
    else { "" }
}

pub fn sniff_image_mime_type(bytes: &[u8]) -> Option<&'static str> {
    let b = |p: &[u8]| bytes.starts_with(p);
    if b(&[137, 80, 78, 71, 13, 10, 26, 10]) { Some(mime::PNG) }
    else if b(&[255, 216, 255]) { Some(mime::JPG) }
    else if b(&[71, 73, 70, 56, 57, 97]) { Some(mime::GIF) }
    else if bytes.len() >= 15 && b(b"RIFF") && &bytes[8..15] == b"WEBPVP8" { Some(mime::WEBP) }
    else { None }
}

pub fn normalize_file_mime_type(name: &str, declared: &str, bytes: &[u8]) -> String {
    let name = name.to_ascii_lowercase();
    if name.ends_with(".excalidrawlib") { return mime::EXCALIDRAWLIB.into(); }
    if name.ends_with(".excalidraw") { return mime::EXCALIDRAW.into(); }
    let declared = if declared.is_empty() || declared == "application/octet-stream" { get_mime_type(&name) } else { declared };
    if (declared.is_empty() || declared.starts_with("image/")) && let Some(m) = sniff_image_mime_type(bytes) { return m.into(); }
    declared.into()
}

pub fn generate_id_from_file(bytes: &[u8]) -> String { sha1_smol::Sha1::from(bytes).digest().to_string() }

pub fn new_image_placeholder(app: &AppState, scene_x: f64, scene_y: f64, grid_size: Option<f64>, frame_id: Option<String>) -> Element {
    let [gx, gy] = get_grid_point(scene_x, scene_y, grid_size);
    let size = 100. / app.zoom;
    new_image_element(ElementOpts {
        stroke_color: app.current_item_stroke_color.clone(), background_color: app.current_item_background_color.clone(),
        fill_style: app.current_item_fill_style, stroke_width: app.current_item_stroke_width(false), stroke_style: app.current_item_stroke_style,
        roughness: app.current_item_roughness, roundness: None, opacity: app.current_item_opacity, locked: false, frame_id,
        x: gx - size / 2., y: gy - size / 2., width: size, height: size, ..Default::default()
    }, None, None, None, None)
}

pub fn get_image_natural_dimensions(e: &Element, natural_width: f64, natural_height: f64, view_height: f64, zoom: f64) -> (f64, f64, f64, f64) {
    let min_height = (view_height - 120.).max(160.);
    let max_height = min_height.min((view_height * 0.5).floor() / zoom);
    let height = natural_height.min(max_height);
    let width = height * (natural_width / natural_height);
    (e.x + e.width / 2. - width / 2., e.y + e.height / 2. - height / 2., width, height)
}

pub fn initialize_image_element(placeholder: &Element, file_id: &str, natural: Option<(f64, f64)>, view_height: f64, zoom: f64) -> Element {
    new_element_with(placeholder, |e| {
        if let Some((nw, nh)) = natural {
            let (x, y, w, h) = get_image_natural_dimensions(e, nw, nh, view_height, zoom);
            (e.x, e.y, e.width, e.height) = (x, y, w, h);
            if let Some(i) = e.image_mut() { i.crop = None; }
        }
        if let Some(i) = e.image_mut() { i.file_id = Some(file_id.into()); }
    }, false)
}

pub fn position_elements_on_grid(units: &[Vec<Element>], center_x: f64, center_y: f64, padding: f64) -> Vec<Element> {
    if units.is_empty() { return vec![]; }
    let cols = ((units.len() as f64).sqrt().ceil() as usize).max(1);
    let rows: Vec<&[Vec<Element>]> = units.chunks(cols).collect();
    let mut total_h = 0.;
    let props: Vec<(Vec<([f64; 4], f64, f64)>, f64, f64)> = rows.iter().map(|row| {
        let ub: Vec<_> = row.iter().map(|u| { let b = get_common_bounds(u.iter(), u); (b, b[2] - b[0], b[3] - b[1]) }).collect();
        let w = ub.iter().map(|u| u.1).sum::<f64>() + padding * (ub.len().saturating_sub(1)) as f64;
        let h = ub.iter().map(|u| u.2).fold(0., f64::max);
        total_h += h;
        (ub, w, h)
    }).collect();
    let mut y = center_y - (total_h + (rows.len() - 1) as f64 * padding) / 2.;
    let mut res = vec![];
    for (row, (ub, rw, rh)) in rows.iter().zip(props) {
        let mut x = center_x - rw / 2.;
        for (unit, (b, w, _)) in row.iter().zip(ub) {
            let (dx, dy) = (x - b[0], y - b[1]);
            res.extend(unit.iter().map(|e| new_element_with(e, |e| { e.x += dx; e.y += dy; }, false)));
            x += w + padding;
        }
        y += rh + padding;
    }
    res
}
