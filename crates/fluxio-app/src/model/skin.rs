//! What a theme (Lagon, Galet, Récif) decides: sizes in pixels at 100 % zoom, and colors.

/// The look of the interface, given as values: views read them and never ask which theme it is.
#[derive(Debug, PartialEq)]
pub struct Skin {
    pub tab_bar_height: f32,
    pub toolbar_height: f32,
    /// Row of a branch, a tag or another ref in the left panel.
    pub ref_row: f32,
    /// Row of a file in the right panel.
    pub file_row: f32,
    /// Row of a commit.
    pub commit_row: f32,
    /// Widest lane of the graph.
    pub lane_width: f32,
    pub line_width: f32,
    /// Node with the initials of an author.
    pub node: f32,
    /// Strength of the lane color behind a row, from its node to its message.
    pub band_opacity: f32,
    /// Strength of the lane color behind the label of a ref.
    pub label_opacity: f32,
    pub lanes: LaneColors,
}

/// Colors of the lanes as `0xRRGGBB`: neighbours stand apart, and a lane keeps its hue in both modes.
#[derive(Debug, PartialEq)]
pub struct LaneColors {
    pub on_dark: [u32; 10],
    pub on_light: [u32; 10],
}

impl LaneColors {
    pub fn color(&self, lane: usize, dark: bool) -> u32 {
        let colors = match dark {
            true => &self.on_dark,
            false => &self.on_light,
        };
        colors[lane % colors.len()]
    }
}

/// The default theme.
pub static LAGON: Skin = Skin {
    tab_bar_height: 32.0,
    toolbar_height: 44.0,
    ref_row: 24.0,
    file_row: 24.0,
    commit_row: 30.0,
    lane_width: 22.0,
    line_width: 2.0,
    node: 22.0,
    band_opacity: 0.15,
    label_opacity: 0.35,
    lanes: LaneColors {
        on_dark: [
            0x5AA9E6, 0xF28C6B, 0x7BC47F, 0xC792EA, 0xF2C14E, 0x4FC1B9, 0xE8739A, 0x9AA8F0,
            0xB5D35A, 0xD99A5B,
        ],
        on_light: [
            0x1F6FB5, 0xC4501F, 0x2E7D32, 0x8E44AD, 0x9A6B00, 0x0F7C75, 0xC2185B, 0x4E5BC7,
            0x5F7F12, 0xA0522D,
        ],
    },
};
