use super::app_state::{AppState, BoxSelectionMode, InputDevice, STATS_ELEMENT_PROPERTIES, STATS_GENERAL};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardPrefs {
    pub show_hints: bool,
    pub box_selection: String,
    pub input_device: String,
    pub zen_mode: bool,
    pub stats: bool,
    pub stats_panels: u8,
    pub snap_to_objects: bool,
    pub arrow_binding: bool,
    pub midpoint_snapping: bool,
}

impl Default for BoardPrefs {
    fn default() -> Self { BoardPrefs::of(&AppState::default()) }
}

impl BoardPrefs {
    pub fn of(a: &AppState) -> BoardPrefs {
        BoardPrefs {
            show_hints: a.show_hints, box_selection: a.box_selection_mode.as_str().into(), input_device: a.input_device.as_str().into(),
            zen_mode: a.zen_mode_enabled, stats: a.stats.open, stats_panels: a.stats.panels, snap_to_objects: a.objects_snap_mode_enabled,
            arrow_binding: a.binding_preference, midpoint_snapping: a.is_midpoint_snapping_enabled,
        }
    }

    pub fn apply(&self, a: &mut AppState) {
        a.show_hints = self.show_hints;
        a.box_selection_mode = BoxSelectionMode::parse(&self.box_selection).unwrap_or(BoxSelectionMode::Contain);
        a.input_device = InputDevice::parse(&self.input_device).unwrap_or(InputDevice::Auto);
        a.zen_mode_enabled = self.zen_mode;
        a.stats.open = self.stats;
        a.stats.panels = self.stats_panels & (STATS_GENERAL | STATS_ELEMENT_PROPERTIES);
        a.objects_snap_mode_enabled = self.snap_to_objects && !a.grid_mode_enabled;
        a.binding_preference = self.arrow_binding;
        a.is_binding_enabled = self.arrow_binding;
        a.is_midpoint_snapping_enabled = self.midpoint_snapping;
    }
}

pub fn load(a: &mut AppState) { crate::settings::prefs().board.apply(a); }

pub fn store(a: &AppState) -> anyhow::Result<()> {
    let mut p = crate::settings::prefs();
    let next = BoardPrefs::of(a);
    if p.board == next { return Ok(()); }
    p.board = next;
    crate::settings::save(&p)
}
