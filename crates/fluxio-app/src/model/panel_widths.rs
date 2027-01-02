//! How narrow and how wide the panels on both sides of the graph can be, in a window of any size.

use std::ops::Range;

/// Room for the sections, their buttons, and most names of branches.
const MIN_REFS: f32 = 240.0;
/// Room for the message of a commit, or for some code.
const MIN_CENTER: f32 = 300.0;
/// Room for the buttons of a commit and of its files in every language.
const MIN_DETAIL: f32 = 300.0;

/// Width under which both panels and the graph do not fit.
pub const MIN_ROOM: f32 = MIN_REFS + MIN_CENTER + MIN_DETAIL;

/// What each part can take. The side panels keep the width the user gave them, within these limits.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelWidths {
    pub refs: Range<f32>,
    /// The graph or the diff, with the right panel.
    pub min_pane: f32,
    pub min_center: f32,
    pub detail: Range<f32>,
}

impl PanelWidths {
    /// The limits in `room`, where the left panel takes `left`, or nothing when it is hidden.
    pub fn fit(room: f32, left: Option<f32>, zoom: f32) -> Self {
        let min_refs = MIN_REFS * zoom;
        let min_detail = MIN_DETAIL * zoom;
        let taken = left.map_or(0.0, |_| min_refs);
        // The graph gives way first: a panel cut by the edge of the window cannot be used.
        let min_center = (room - taken - min_detail).clamp(0.0, MIN_CENTER * zoom);
        let min_pane = min_center + min_detail;
        let max_refs = (room - min_pane).max(min_refs);
        let pane = room - left.map_or(0.0, |width| width.clamp(min_refs, max_refs));
        Self {
            refs: min_refs..max_refs,
            min_pane,
            min_center,
            detail: min_detail..(pane - min_center).max(min_detail),
        }
    }
}
