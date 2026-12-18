use super::consts::*;
use super::types::{Arrowhead, BindMode, FillStyle, StrokeStyle, StrokeVariability, TextAlign};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($v:ident = $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($v),* }
        impl $name {
            pub fn as_str(self) -> &'static str { match self { $($name::$v => $s),* } }
            pub fn parse(s: &str) -> Option<$name> { match s { $($s => Some($name::$v),)* _ => None } }
        }
    };
}

str_enum!(
    ToolType {
        Selection = "selection", Lasso = "lasso", Rectangle = "rectangle", Diamond = "diamond", Ellipse = "ellipse",
        Arrow = "arrow", Line = "line", FreeDraw = "freedraw", Text = "text", Image = "image", Eraser = "eraser",
        Hand = "hand", Frame = "frame", MagicFrame = "magicframe", StickyNote = "stickynote", Embeddable = "embeddable",
        Laser = "laser", Autoshape = "autoshape", BucketFill = "bucketfill",
    }
);
str_enum!(StrokeWidthKey { Thin = "thin", Medium = "medium", Bold = "bold" });
str_enum!(
    StrokeRoundness { Round = "round", Sharp = "sharp" }
);
str_enum!(ArrowType { Sharp = "sharp", Round = "round", Elbow = "elbow" });
str_enum!(
    BoxSelectionMode { Contain = "contain", Overlap = "overlap" }
);
str_enum!(
    InputDevice { Auto = "auto", Trackpad = "trackpad", Mouse = "mouse" }
);

impl InputDevice {
    pub fn resolve(self) -> InputDevice { if self == InputDevice::Auto { InputDevice::Trackpad } else { self } }
}

pub const STATS_GENERAL: u8 = 1;
pub const STATS_ELEMENT_PROPERTIES: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats { pub open: bool, pub panels: u8 }

impl ArrowType {
    pub fn next(self) -> ArrowType { match self { ArrowType::Sharp => ArrowType::Round, ArrowType::Round => ArrowType::Elbow, ArrowType::Elbow => ArrowType::Sharp } }
}

impl StrokeWidthKey {
    pub fn stroke_width(self, freedraw: bool) -> f64 {
        let i = match self { StrokeWidthKey::Thin => 0, StrokeWidthKey::Medium => 1, StrokeWidthKey::Bold => 2 };
        if freedraw { FREEDRAW_STROKE_WIDTH[i] } else { STROKE_WIDTH[i] }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActiveTool {
    pub ty: ToolType,
    pub locked: bool,
    pub from_selection: bool,
    pub last_active_tool: Option<ToolType>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreferredSelectionTool { pub ty: ToolType, pub initialized: bool }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRendering { pub enabled: bool, pub name: bool, pub outline: bool, pub clip: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedLinearElement { pub element_id: String, pub is_editing: bool }

#[derive(Clone, Debug, PartialEq)]
pub struct AppState {
    pub active_tool: ActiveTool,
    pub preferred_selection_tool: PreferredSelectionTool,
    pub current_item_stroke_color: String,
    pub current_item_background_color: String,
    pub current_item_stickynote_stroke_color: String,
    pub current_item_stickynote_background_color: String,
    pub current_item_fill_style: FillStyle,
    pub current_item_stroke_width_key: StrokeWidthKey,
    pub current_item_stroke_style: StrokeStyle,
    pub current_item_roughness: f64,
    pub current_item_stroke_variability: StrokeVariability,
    pub current_item_opacity: f64,
    pub current_item_font_family: u32,
    pub current_item_font_size: f64,
    pub current_item_text_align: TextAlign,
    pub current_item_start_arrowhead: Option<Arrowhead>,
    pub current_item_end_arrowhead: Option<Arrowhead>,
    pub current_item_roundness: StrokeRoundness,
    pub current_item_arrow_type: ArrowType,
    pub selected_element_ids: BTreeSet<String>,
    pub previous_selected_element_ids: BTreeSet<String>,
    pub selected_group_ids: BTreeMap<String, bool>,
    pub editing_group_id: Option<String>,
    pub selected_linear_element: Option<SelectedLinearElement>,
    pub editing_text_element: Option<String>,
    pub is_cropping: bool,
    pub cropping_element_id: Option<String>,
    pub active_locked_id: Option<String>,
    pub locked_multi_selections: BTreeSet<String>,
    pub frame_rendering: FrameRendering,
    pub editing_frame: Option<String>,
    pub frame_to_highlight: Option<String>,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub zoom: f64,
    pub grid_size: f64,
    pub grid_step: f64,
    pub grid_mode_enabled: bool,
    pub objects_snap_mode_enabled: bool,
    pub is_binding_enabled: bool,
    pub binding_preference: bool,
    pub is_midpoint_snapping_enabled: bool,
    pub bind_mode: BindMode,
    pub view_background_color: String,
    pub name: Option<String>,
    pub show_hints: bool,
    pub box_selection_mode: BoxSelectionMode,
    pub input_device: InputDevice,
    pub zen_mode_enabled: bool,
    pub view_mode_enabled: bool,
    pub stats: Stats,
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            active_tool: ActiveTool { ty: ToolType::Selection, locked: false, from_selection: false, last_active_tool: None },
            preferred_selection_tool: PreferredSelectionTool { ty: ToolType::Selection, initialized: false },
            current_item_stroke_color: DEFAULT_STROKE_COLOR.into(),
            current_item_background_color: DEFAULT_BACKGROUND_COLOR.into(),
            current_item_stickynote_stroke_color: DEFAULT_STROKE_COLOR.into(),
            current_item_stickynote_background_color: DEFAULT_STICKY_NOTE_BG.into(),
            current_item_fill_style: FillStyle::Solid,
            current_item_stroke_width_key: StrokeWidthKey::Medium,
            current_item_stroke_style: StrokeStyle::Solid,
            current_item_roughness: DEFAULT_ROUGHNESS,
            current_item_stroke_variability: StrokeVariability::Constant,
            current_item_opacity: DEFAULT_OPACITY,
            current_item_font_family: DEFAULT_FONT_FAMILY,
            current_item_font_size: DEFAULT_FONT_SIZE,
            current_item_text_align: TextAlign::Left,
            current_item_start_arrowhead: None,
            current_item_end_arrowhead: Some(Arrowhead::Arrow),
            current_item_roundness: StrokeRoundness::Round,
            current_item_arrow_type: ArrowType::Round,
            selected_element_ids: BTreeSet::new(),
            previous_selected_element_ids: BTreeSet::new(),
            selected_group_ids: BTreeMap::new(),
            editing_group_id: None,
            selected_linear_element: None,
            editing_text_element: None,
            is_cropping: false,
            cropping_element_id: None,
            active_locked_id: None,
            locked_multi_selections: BTreeSet::new(),
            frame_rendering: FrameRendering { enabled: true, name: true, outline: true, clip: true },
            editing_frame: None,
            frame_to_highlight: None,
            scroll_x: 0.,
            scroll_y: 0.,
            zoom: DEFAULT_ZOOM,
            grid_size: DEFAULT_GRID_SIZE,
            grid_step: DEFAULT_GRID_STEP as f64,
            grid_mode_enabled: false,
            objects_snap_mode_enabled: false,
            is_binding_enabled: true,
            binding_preference: true,
            is_midpoint_snapping_enabled: true,
            bind_mode: BindMode::Orbit,
            view_background_color: COLOR_WHITE.into(),
            name: None,
            show_hints: false,
            box_selection_mode: BoxSelectionMode::Contain,
            input_device: InputDevice::Auto,
            zen_mode_enabled: false,
            view_mode_enabled: false,
            stats: Stats { open: false, panels: STATS_GENERAL | STATS_ELEMENT_PROPERTIES },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageConf {
    pub browser: bool,
    pub export: bool,
    pub server: bool,
    pub history: bool,
}

const fn conf(browser: bool, export: bool, server: bool, history: bool) -> StorageConf { StorageConf { browser, export, server, history } }

pub const APP_STATE_STORAGE_CONF: &[(&str, StorageConf)] = &[
    ("activeTool", conf(true, false, false, false)),
    ("preferredSelectionTool", conf(true, false, false, false)),
    ("currentItemStrokeColor", conf(true, false, false, false)),
    ("currentItemBackgroundColor", conf(true, false, false, false)),
    ("currentItemStickynoteStrokeColor", conf(true, false, false, false)),
    ("currentItemStickynoteBackgroundColor", conf(true, false, false, false)),
    ("currentItemFillStyle", conf(true, false, false, false)),
    ("currentItemStrokeWidthKey", conf(true, false, false, false)),
    ("currentItemStrokeStyle", conf(true, false, false, false)),
    ("currentItemRoughness", conf(true, false, false, false)),
    ("currentItemStrokeVariability", conf(true, false, false, false)),
    ("currentItemOpacity", conf(true, false, false, false)),
    ("currentItemFontFamily", conf(true, false, false, false)),
    ("currentItemFontSize", conf(true, false, false, false)),
    ("currentItemTextAlign", conf(true, false, false, false)),
    ("currentItemStartArrowhead", conf(true, false, false, false)),
    ("currentItemEndArrowhead", conf(true, false, false, false)),
    ("currentItemRoundness", conf(true, false, false, false)),
    ("currentItemArrowType", conf(true, false, false, false)),
    ("selectedElementIds", conf(true, false, false, true)),
    ("previousSelectedElementIds", conf(true, false, false, false)),
    ("selectedGroupIds", conf(true, false, false, true)),
    ("editingGroupId", conf(true, false, false, true)),
    ("selectedLinearElement", conf(true, false, false, true)),
    ("editingTextElement", conf(false, false, false, false)),
    ("isCropping", conf(false, false, false, false)),
    ("croppingElementId", conf(false, false, false, true)),
    ("activeLockedId", conf(false, false, false, true)),
    ("lockedMultiSelections", conf(true, true, true, true)),
    ("frameRendering", conf(false, false, false, false)),
    ("editingFrame", conf(false, false, false, false)),
    ("frameToHighlight", conf(false, false, false, false)),
    ("scrollX", conf(true, false, false, false)),
    ("scrollY", conf(true, false, false, false)),
    ("zoom", conf(true, false, false, false)),
    ("gridSize", conf(true, true, true, false)),
    ("gridStep", conf(true, true, true, false)),
    ("gridModeEnabled", conf(true, true, true, false)),
    ("objectsSnapModeEnabled", conf(true, false, false, false)),
    ("isBindingEnabled", conf(true, false, false, false)),
    ("bindingPreference", conf(true, false, false, false)),
    ("isMidpointSnappingEnabled", conf(true, false, false, false)),
    ("bindMode", conf(true, false, false, false)),
    ("viewBackgroundColor", conf(true, true, true, true)),
    ("name", conf(true, false, false, true)),
    ("showHints", conf(true, false, false, false)),
    ("boxSelectionMode", conf(true, false, false, false)),
    ("inputDevice", conf(true, false, false, false)),
    ("zenModeEnabled", conf(true, false, false, false)),
    ("viewModeEnabled", conf(false, false, false, false)),
    ("stats", conf(true, false, false, false)),
];


impl AppState {
    pub fn for_export(&self) -> super::restore::ExportedAppState {
        super::restore::ExportedAppState {
            view_background_color: self.view_background_color.clone(),
            grid_size: self.grid_size, grid_step: self.grid_step, grid_mode_enabled: self.grid_mode_enabled,
            locked_multi_selections: self.locked_multi_selections.clone(),
        }
    }
    pub fn apply_exported(&mut self, e: &super::restore::ExportedAppState) {
        self.view_background_color = e.view_background_color.clone();
        (self.grid_size, self.grid_step, self.grid_mode_enabled) = (e.grid_size, e.grid_step, e.grid_mode_enabled);
        self.locked_multi_selections = e.locked_multi_selections.clone();
    }
    pub fn current_item_stroke_width(&self, freedraw: bool) -> f64 { self.current_item_stroke_width_key.stroke_width(freedraw) }
}
