use super::align::{Axis, Position};
use super::actions::ConvertibleType;
use super::app_state::{ArrowType, BoxSelectionMode, InputDevice};
use super::types::{Arrowhead, FillStyle, StrokeStyle, StrokeVariability, TextAlign, VerticalAlign};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Selection,
    Lasso,
    Hand,
    Rectangle,
    Diamond,
    Ellipse,
    Arrow,
    Line,
    FreeDraw,
    Text,
    Image,
    Eraser,
    Frame,
    StickyNote,
    Embeddable,
    Autoshape,
    Laser,
    BucketFill,
}

impl Tool {
    pub fn shortcut(self) -> Option<(&'static str, Option<u8>)> {
        Some(match self {
            Tool::Selection => ("v", Some(1)),
            Tool::Rectangle => ("r", Some(2)),
            Tool::Diamond => ("d", Some(3)),
            Tool::Ellipse => ("o", Some(4)),
            Tool::Arrow => ("a", Some(5)),
            Tool::Line => ("l", Some(6)),
            Tool::FreeDraw => ("p", Some(7)),
            Tool::Text => ("t", Some(8)),
            Tool::Image => ("9", Some(9)),
            Tool::Eraser => ("e", Some(0)),
            Tool::Hand => ("h", None),
            Tool::Frame => ("f", None),
            Tool::StickyNote => ("n", None),
            Tool::Laser => ("k", None),
            Tool::BucketFill => ("b", None),
            Tool::Lasso | Tool::Embeddable | Tool::Autoshape => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End { Start, End }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer { Forward, Backward, Front, Back }

#[derive(Clone, Debug, PartialEq)]
pub enum BoardAction {
    Undo,
    Redo,
    SelectAll,
    Deselect,
    Delete,
    Duplicate,
    Copy,
    CopyAsSvg,
    CopyAsPng,
    Cut,
    Paste,
    CopyStyles,
    PasteStyles,
    Group,
    Ungroup,
    Layer(Layer),
    Align(Axis, Position),
    Distribute(Axis),
    FlipHorizontal,
    FlipVertical,
    ToggleLock,
    UnlockAll,
    ToggleCrop,
    FrameFromSelection,
    RemoveFromFrame,
    StrokeColor(String),
    BackgroundColor(String),
    BucketFillColor(String),
    ViewBackgroundColor(String),
    CopyText,
    SelectAllInFrame,
    TextAutoResize,
    UnbindText,
    BindText,
    WrapTextInContainer,
    ToggleWrap,
    SwitchShape(Option<ConvertibleType>, bool),
    FillStyle(FillStyle),
    StrokeWidth(f64),
    StrokeStyle(StrokeStyle),
    Roughness(f64),
    Opacity(f64),
    FontSize(f64),
    FontFamily(u32),
    TextAlign(TextAlign),
    VerticalAlign(VerticalAlign),
    Roundness(bool),
    TogglePolygon,
    FreedrawMode(StrokeVariability),
    Arrowhead(End, Option<Arrowhead>),
    ArrowType(ArrowType),
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ZoomToFit,
    ZoomToSelection,
    ZoomToFitSelection,
    ToggleGrid,
    ToggleSnap,
    ToggleArrowBinding,
    ToggleMidpointSnapping,
    ToggleToolLock,
    ToggleShowHints,
    ToggleZenMode,
    ToggleViewMode,
    ToggleStats,
    ToggleStatsPanel(u8),
    BoxSelection(BoxSelectionMode),
    InputDevice(InputDevice),
    ToggleAppearance,
    ClearCanvas,
    InsertImage,
    ToggleLinearEditor,
    ShowHelp,
    Link,
    CopyElementLink,
    LinkToElement,
    AddToLibrary,
    ToggleLibrary,
    ExportImage,
    SaveToDisk,
    LoadScene,
    AddNoteCard(Option<[f64; 2]>),
    EditNoteCard,
    ToggleNoteCardCollapse,
    OpenNoteCardInTab,
    CreateLinkedNoteCard,
    NoteCardColor(String),
    AutoLayoutCards(fdl_core::board::note_card::CardLayoutMode),
    RefreshNoteCards,
}

impl BoardAction {
    pub fn in_view_mode(&self) -> bool {
        use BoardAction::*;
        matches!(self, ZoomIn | ZoomOut | ResetZoom | ZoomToFit | ZoomToSelection | ZoomToFitSelection | ToggleGrid | ToggleSnap | ToggleArrowBinding
            | ToggleMidpointSnapping | ToggleToolLock | ToggleShowHints | ToggleZenMode | ToggleViewMode | ToggleStats | ToggleStatsPanel(_) | BoxSelection(_)
            | InputDevice(_) | ToggleAppearance | ShowHelp | Copy | CopyAsPng | CopyAsSvg | CopyText | Deselect | ExportImage | SaveToDisk
            | EditNoteCard | OpenNoteCardInTab | RefreshNoteCards)
    }
}
