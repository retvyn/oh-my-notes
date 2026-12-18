use super::binding::BindingHooks;
use super::bounds::get_common_bounding_box;
use super::duplicate::{DuplicateMode, duplicate_elements};
use super::fuzzy::deburr;
use super::mutate::get_updated_timestamp;
use super::random::random_id;
use super::restore::{RestoreOpts, is_valid_library, restore_elements};
use super::types::{Element, ElementType};
use super::utils::array_to_map;
use serde_json::{Map, Value};

pub const EXPORT_DATA_TYPE_LIBRARY: &str = "excalidrawlib";
pub const LIBRARY_FILE_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryStatus { Published, Unpublished }

impl LibraryStatus {
    pub fn as_str(self) -> &'static str { match self { LibraryStatus::Published => "published", LibraryStatus::Unpublished => "unpublished" } }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryItem {
    pub id: String,
    pub status: LibraryStatus,
    pub elements: Vec<Element>,
    pub created: i64,
    pub name: Option<String>,
    pub extra: Map<String, Value>,
}

impl LibraryItem {
    pub fn new(elements: Vec<Element>) -> LibraryItem {
        LibraryItem { id: random_id(), status: LibraryStatus::Unpublished, elements, created: get_updated_timestamp(), name: None, extra: Map::new() }
    }
}

fn restore_library_item(raw: Option<&Value>, mut item: LibraryItem) -> Option<LibraryItem> {
    item.elements = restore_elements(raw, None, &RestoreOpts::default()).into_iter().filter(|e| !e.is_deleted).collect();
    (!item.elements.is_empty()).then_some(item)
}

pub fn restore_library_items(items: Option<&Value>, default_status: LibraryStatus) -> Vec<LibraryItem> {
    let mut out = vec![];
    for raw in items.and_then(Value::as_array).into_iter().flatten() {
        let restored = if raw.is_array() {
            restore_library_item(Some(raw), LibraryItem { status: default_status, ..LibraryItem::new(vec![]) })
        } else if let Some(o) = raw.as_object() {
            let truthy_str = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
            let status = match o.get("status").and_then(Value::as_str) { Some("published") => LibraryStatus::Published, Some("unpublished") => LibraryStatus::Unpublished, _ => default_status };
            let created = o.get("created").and_then(Value::as_f64).filter(|c| *c != 0.).map_or_else(get_updated_timestamp, |c| c as i64);
            let extra: Map<String, Value> = o.iter().filter(|(k, _)| !matches!(k.as_str(), "id" | "status" | "elements" | "created" | "name")).map(|(k, v)| (k.clone(), v.clone())).collect();
            let name = o.get("name").and_then(Value::as_str).map(str::to_owned);
            restore_library_item(o.get("elements"), LibraryItem { id: truthy_str("id").unwrap_or_else(random_id), status, elements: vec![], created, name, extra })
        } else { None };
        out.extend(restored);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryError {
    Json(String),
    Invalid,
}

pub fn parse_library_json(s: &str, default_status: LibraryStatus) -> Result<Vec<LibraryItem>, LibraryError> {
    let v: Value = serde_json::from_str(s).map_err(|e| LibraryError::Json(e.to_string()))?;
    if !is_valid_library(&v) { return Err(LibraryError::Invalid); }
    let items = v.get("libraryItems").filter(|x| !x.is_null()).or_else(|| v.get("library"));
    Ok(restore_library_items(items, default_status))
}

pub fn is_unique_item(existing: &[LibraryItem], target: &LibraryItem) -> bool {
    !existing.iter().any(|i| i.elements.len() == target.elements.len()
        && i.elements.iter().zip(&target.elements).all(|(a, b)| a.id == b.id && a.version_nonce == b.version_nonce))
}

pub fn merge_library_items(local: &[LibraryItem], other: &[LibraryItem]) -> Vec<LibraryItem> {
    let mut out: Vec<LibraryItem> = other.iter().filter(|i| is_unique_item(local, i)).cloned().collect();
    out.extend(local.iter().cloned());
    out
}

pub fn library_disabled_type(elements: &[Element]) -> Option<ElementType> {
    [ElementType::Iframe, ElementType::Embeddable, ElementType::Image].into_iter().find(|t| elements.iter().any(|e| e.ty() == *t))
}

pub fn duplicate_for_insert(items: &[LibraryItem], hooks: &dyn BindingHooks) -> Vec<LibraryItem> {
    items.iter().map(|i| LibraryItem { elements: duplicate_elements(&i.elements, DuplicateMode::Everything { preserve_frame_children_order: true }, true, None, hooks).duplicated_elements, ..i.clone() }).collect()
}

pub fn distribute_library_items_on_square_grid(items: &[LibraryItem]) -> Vec<Element> {
    const PADDING: f64 = 50.;
    let per_row = (items.len() as f64).sqrt().ceil().max(1.) as usize;
    let bbox = |i: &LibraryItem| { let m = array_to_map(&i.elements); get_common_bounding_box(i.elements.iter(), &m) };
    let boxes: Vec<_> = items.iter().map(bbox).collect();
    let max_height_row = |row: usize| boxes.iter().skip(row * per_row).take(per_row).fold(0f64, |a, b| a.max(b.height));
    let max_width_col = |col: usize| boxes.iter().enumerate().filter(|(i, _)| i % per_row == col).fold(0f64, |a, (_, b)| a.max(b.width));
    let (mut col_x, mut row_y, mut row_h) = (0., 0., 0.);
    let (mut col, mut row) = (0, 0);
    let mut out = vec![];
    for (index, (item, b)) in items.iter().zip(&boxes).enumerate() {
        if index > 0 && index % per_row == 0 {
            row_y += row_h + PADDING;
            col_x = 0.;
            col = 0;
            row += 1;
        }
        if col == 0 { row_h = max_height_row(row); }
        let col_w = max_width_col(col);
        let (cx, cy) = ((col_w - b.width) / 2., (row_h - b.height) / 2.);
        out.extend(item.elements.iter().map(|e| { let mut e = e.clone(); e.x += col_x + cx - b.min_x; e.y += row_y + cy - b.min_y; e }));
        col_x += col_w + PADDING;
        col += 1;
    }
    out
}

pub fn filter_library_items<'a>(items: &'a [LibraryItem], query: &str) -> Vec<&'a LibraryItem> {
    let q = deburr(&query.trim().to_lowercase());
    if q.is_empty() { return vec![]; }
    items.iter().filter(|i| { let n = i.name.as_deref().unwrap_or(""); !n.trim().is_empty() && deburr(&n.to_lowercase()).contains(&q) }).collect()
}

pub fn toggle_item_selection(ordered: &[&str], selected: &[String], last: Option<&str>, id: &str, shift: bool) -> (Vec<String>, Option<String>) {
    if selected.iter().any(|s| s == id) {
        return (selected.iter().filter(|s| *s != id).cloned().collect(), None);
    }
    let range = shift.then(|| last.and_then(|l| Some((ordered.iter().position(|x| *x == l)?, ordered.iter().position(|x| *x == id)?)))).flatten();
    let next = match range {
        Some((a, b)) => {
            let (lo, hi) = (a.min(b), a.max(b));
            ordered.iter().enumerate().filter(|(i, x)| (lo..=hi).contains(i) || selected.iter().any(|s| s == *x)).map(|(_, x)| x.to_string()).collect()
        }
        None => { let mut v = selected.to_vec(); v.push(id.to_string()); v }
    };
    (next, Some(id.to_string()))
}
