use super::app_state::AppState;
use super::groups::{elements_are_in_same_group, is_element_in_group};
use super::types::Element;
use crate::app_url::Target;

pub const ELEMENT_LINK_KEY: &str = "element";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkId { Element(String), Group(String) }

impl LinkId {
    pub fn id(&self) -> &str { match self { LinkId::Element(s) | LinkId::Group(s) => s } }
}

pub fn can_create_link_from_elements(selected: &[&Element]) -> bool {
    selected.len() == 1 || (selected.len() > 1 && elements_are_in_same_group(selected))
}

pub fn get_link_id_and_type_from_selection(selected: &[&Element], a: &AppState) -> Option<LinkId> {
    if selected.is_empty() || !can_create_link_from_elements(selected) { return None; }
    if let [e] = selected { return Some(LinkId::Element(e.id.clone())); }
    let group = a.selected_group_ids.iter().find(|(_, on)| **on).map(|(g, _)| g.clone()).or_else(|| a.selected_group_ids.keys().next().cloned());
    group.or_else(|| selected[0].group_ids.first().cloned()).map(LinkId::Group)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardPlace { pub top: Option<String>, pub doc: String, pub block: Option<String> }

pub fn element_link(place: &BoardPlace, id: &str) -> String {
    Target::Doc { top: place.top.clone(), doc: place.doc.clone(), block: place.block.clone(), comment: None, element: Some(id.to_string()) }.to_url()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElementLink {
    Board { place: BoardPlace, element: String },
    Web(String),
}

impl ElementLink {
    pub fn element(&self) -> &str { match self { ElementLink::Board { element, .. } | ElementLink::Web(element) => element } }
}

pub fn parse_element_link(url: &str) -> Option<ElementLink> {
    let url = url.trim();
    if let Ok(Target::Doc { top, doc, block, element: Some(element), .. }) = Target::parse(url) {
        return Some(ElementLink::Board { place: BoardPlace { top, doc, block }, element });
    }
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) { return None; }
    let rest = rest.split_once('#').map_or(rest, |(r, _)| r);
    let (_, query) = rest.split_once('?')?;
    query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == ELEMENT_LINK_KEY)
        .and_then(|(_, v)| crate::app_url::decode(v)).filter(|v| !v.is_empty()).map(ElementLink::Web)
}

pub fn is_element_link(url: &str) -> bool { parse_element_link(url).is_some() }

pub fn get_elements_from_id<'a>(elements: &'a [Element], id: &str) -> Vec<&'a Element> {
    if let Some(e) = elements.iter().find(|e| e.id == id && !e.is_deleted) { return vec![e]; }
    elements.iter().filter(|e| !e.is_deleted && is_element_in_group(e, id)).collect()
}
