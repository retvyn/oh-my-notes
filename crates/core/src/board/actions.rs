use super::app_state::AppState;
use super::history::CaptureUpdateAction;
use super::types::Element;

#[derive(Clone, Debug)]
pub struct ActionResult {
    pub elements: Option<Vec<Element>>,
    pub app_state: Option<AppState>,
    pub capture_update: CaptureUpdateAction,
}

impl ActionResult {
    pub fn new(elements: Option<Vec<Element>>, app_state: Option<AppState>, capture_update: CaptureUpdateAction) -> Self { ActionResult { elements, app_state, capture_update } }
    pub fn none() -> Self { ActionResult { elements: None, app_state: None, capture_update: CaptureUpdateAction::Eventually } }
}

pub fn update_active_tool(a: &AppState, ty: super::app_state::ToolType) -> super::app_state::ActiveTool {
    super::app_state::ActiveTool { ty, from_selection: false, ..a.active_tool.clone() }
}

mod align;
mod canvas;
mod convert;
mod delete;
mod duplicate;
mod flip;
mod frame;
mod group;
mod lock;
mod properties;
mod select;
mod styles;
mod text;
mod wrap;
mod zindex;
pub use align::*;
pub use canvas::*;
pub use convert::*;
pub use delete::*;
pub use duplicate::*;
pub use flip::*;
pub use frame::*;
pub use group::*;
pub use lock::*;
pub use properties::*;
pub use select::*;
pub use styles::*;
pub use text::*;
pub use wrap::*;
pub use zindex::*;
