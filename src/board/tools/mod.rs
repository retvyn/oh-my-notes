pub mod autoshape;
pub mod bucket;
pub mod crop;
pub mod eraser;
pub mod flowchart;
pub mod freedraw;
pub mod image;
pub mod lasso;
pub mod laser;
pub mod linear;
pub mod selection;
pub mod shape;
pub mod text;

use super::BoardView;
use super::app_state::ToolType;

pub(crate) fn tool_done(me: &mut BoardView) {
    if !me.app.active_tool.locked {
        me.app.active_tool = super::actions::update_active_tool(&me.app, me.app.preferred_selection_tool.ty);
        if me.app.active_tool.ty != ToolType::Selection { me.app.active_tool.ty = ToolType::Selection; }
    }
}
