use std::f64::consts::PI;

pub const TEXT_AUTOWRAP_THRESHOLD: f64 = 36.;
pub const TEXT_VIEWPORT_PADDING: f64 = 20.;
pub const TEXT_MAX_WRAP_WIDTH: f64 = 800.;
pub const DRAGGING_THRESHOLD: f64 = 10.;
pub const MINIMUM_ARROW_SIZE: f64 = 20.;
pub const LINE_CONFIRM_THRESHOLD: f64 = 8.;
pub const ELEMENT_SHIFT_TRANSLATE_AMOUNT: f64 = 5.;
pub const ELEMENT_TRANSLATE_AMOUNT: f64 = 1.;
pub const TEXT_TO_CENTER_SNAP_THRESHOLD: f64 = 30.;
pub const SHIFT_LOCKING_ANGLE: f64 = PI / 12.;

pub const FONT_SIZES: [f64; 4] = [16., 20., 28., 36.];

pub mod font_family {
    pub const VIRGIL: u32 = 1;
    pub const HELVETICA: u32 = 2;
    pub const CASCADIA: u32 = 3;
    pub const EXCALIFONT: u32 = 5;
    pub const NUNITO: u32 = 6;
    pub const LILITA_ONE: u32 = 7;
    pub const COMIC_SHANNS: u32 = 8;
    pub const LIBERATION_SANS: u32 = 9;
    pub const ASSISTANT: u32 = 10;
    pub const ALL: [u32; 9] = [VIRGIL, HELVETICA, CASCADIA, EXCALIFONT, NUNITO, LILITA_ONE, COMIC_SHANNS, LIBERATION_SANS, ASSISTANT];
    pub fn is_monospace(f: u32) -> bool { f == CASCADIA || f == COMIC_SHANNS }
}

pub struct FrameStyle;
impl FrameStyle {
    pub const STROKE_COLOR: &'static str = "#bbb";
    pub const STROKE_WIDTH: f64 = 2.;
    pub const RADIUS: f64 = 8.;
    pub const NAME_OFFSET_Y: f64 = 3.;
    pub const NAME_COLOR_LIGHT: &'static str = "#999999";
    pub const NAME_COLOR_DARK: &'static str = "#7a7a7a";
    pub const NAME_FONT_SIZE: f64 = 14.;
    pub const NAME_LINE_HEIGHT: f64 = 1.25;
}

pub const MIN_FONT_SIZE: f64 = 1.;
pub const DEFAULT_FONT_SIZE: f64 = 20.;
pub const STICKY_NOTE_MIN_FONT_SIZE: f64 = 16.;
pub const STICKY_NOTE_MAX_FONT_SIZE: f64 = 512.;
pub const STICKY_NOTE_FALLBACK_FONT_SIZE: f64 = 28.;
pub const STICKY_NOTE_FONT_STEP: f64 = 2.;
pub const STICKY_NOTE_PADDING: f64 = 16.;
pub const STICKY_NOTE_FOOTER_HEIGHT: f64 = 20.;
pub const STICKY_NOTE_FOOTER_FONT_SIZE: f64 = 12.;
pub const STICKY_NOTE_FOOTER_BASELINE_FROM_BOTTOM: f64 = 14.;
pub const STICKY_NOTE_FOOTER_MIN_BODY_WIDTH_FOR_YEAR: f64 = 80.;
pub const STICKY_NOTE_BODY_INSET_Y: f64 = STICKY_NOTE_PADDING * 2. + STICKY_NOTE_FOOTER_HEIGHT;
pub const DEFAULT_STICKY_NOTE_SIZE: f64 = 250.;
pub const STICKY_NOTE_MIN_SIZE: f64 = 75.;
pub const STICKY_NOTE_SHADOW_OFFSET: f64 = 3.;
pub const STICKY_NOTE_SHADOW_OPACITY: f64 = 0.16;
pub const DEFAULT_STICKY_NOTE_BG: &str = "#ffdf6b";

pub const DEFAULT_FONT_FAMILY: u32 = font_family::EXCALIFONT;
pub const DEFAULT_TRANSFORM_HANDLE_SPACING: f64 = 2.;
pub const SIDE_RESIZING_THRESHOLD: f64 = 2. * DEFAULT_TRANSFORM_HANDLE_SPACING;
pub const EPSILON: f64 = 0.00001;
pub const DEFAULT_COLLISION_THRESHOLD: f64 = 2. * SIDE_RESIZING_THRESHOLD - EPSILON;
pub const COLOR_WHITE: &str = "#ffffff";
pub const COLOR_CHARCOAL_BLACK: &str = "#1e1e1e";
pub const DEFAULT_GRID_SIZE: f64 = 20.;
pub const DEFAULT_GRID_STEP: u32 = 5;

pub const ZOOM_STEP: f64 = 0.1;
pub const MIN_ZOOM: f64 = 0.1;
pub const MAX_ZOOM: f64 = 30.;

pub const MAX_DECIMALS_FOR_SVG_EXPORT: i32 = 2;
pub const DEFAULT_EXPORT_PADDING: f64 = 10.;
pub const MAX_IMAGE_WIDTH_OR_HEIGHT: f64 = 1440.;
pub const MAX_IMAGE_FILE_SIZE_BYTES: usize = 4 * 1024 * 1024;

pub const EXCALIDRAW_FILE_VERSION: u32 = 2;
pub const EXPORT_DATA_TYPE_EXCALIDRAW: &str = "excalidraw";
pub const EXPORT_DATA_TYPE_CLIPBOARD: &str = "excalidraw/clipboard";

pub const BOUND_TEXT_PADDING: f64 = 5.;
pub const ARROW_LABEL_WIDTH_FRACTION: f64 = 0.7;
pub const ARROW_LABEL_FONT_SIZE_TO_MIN_WIDTH_RATIO: f64 = 11.;

pub const ELEMENT_READY_TO_ERASE_OPACITY: f64 = 20.;
pub const ELEMENT_PENDING_DRAW_SHAPE_OPACITY: f64 = 70.;
pub const DEFAULT_PROPORTIONAL_RADIUS: f64 = 0.25;
pub const DEFAULT_ADAPTIVE_RADIUS: f64 = 32.;

pub const ROUGHNESS_ARCHITECT: f64 = 0.;
pub const ROUGHNESS_ARTIST: f64 = 1.;
pub const ROUGHNESS_CARTOONIST: f64 = 2.;

pub const STROKE_WIDTH: [f64; 4] = [1., 2., 4., 8.];
pub const FREEDRAW_STROKE_WIDTH: [f64; 4] = [0.5, 1., 2., 4.];

pub const DEFAULT_STROKE_COLOR: &str = COLOR_CHARCOAL_BLACK;
pub const DEFAULT_BACKGROUND_COLOR: &str = "transparent";
pub const DEFAULT_STROKE_WIDTH: f64 = 2.;
pub const DEFAULT_ROUGHNESS: f64 = ROUGHNESS_ARTIST;
pub const DEFAULT_OPACITY: f64 = 100.;

pub const MIN_WIDTH_OR_HEIGHT: f64 = 1.;
pub const DEFAULT_STROKE_STREAMLINE: f64 = 0.5;
pub const DEFAULT_ZOOM: f64 = 1.;
pub const DEFAULT_LINE_HEIGHT: f64 = 1.25;
