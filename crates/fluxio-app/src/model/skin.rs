//! What a theme (Lagon, Galet, Récif) decides: sizes in pixels at 100 % zoom, and colors.

/// The look of the interface, given as values: views read them and never ask which theme it is.
#[derive(Debug, PartialEq)]
pub struct Skin {
    /// Colors of both modes, in the theme format of GPUI Kit.
    pub palette: &'static str,
    /// How opaque the frame is where the system blurs what is behind the window.
    pub frame_opacity: f32,
    /// Space between the content pane and the edges of the window, and inside it around the panel.
    pub gutter: f32,
    pub pane_radius: f32,
    pub panel_radius: f32,
    /// Corners of a row, a tab or a small button.
    pub row_radius: f32,
    /// Size of the text of the lists.
    pub text: f32,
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
    /// Strength of the line from the label of a ref to its node.
    pub link_opacity: f32,
    /// Strength of the bar of the lane color before a message.
    pub bar_opacity: f32,
    /// Strength of the lane color behind the label of a ref.
    pub label_opacity: f32,
    /// Behind a selected row.
    pub selection: Shades,
    pub lanes: LaneColors,
}

/// The frame that lets the most through and still keeps the normal text readable on any desktop.
pub const CLEAREST_FRAME: f32 = 0.65;

/// The most transparent a frame can be set, in percent.
pub const MAX_TRANSPARENCY: u8 = 35;

/// How far the quiet text of the frame moves towards the normal one, from 0 to 1: the more the
/// desktop shows through a frame of this opacity, the stronger its text.
pub fn quiet_text_boost(frame_opacity: f32) -> f32 {
    ((1.0 - frame_opacity) / (1.0 - CLEAREST_FRAME)).clamp(0.0, 1.0)
}

/// One color as `0xRRGGBB`, for each mode.
#[derive(Debug, PartialEq)]
pub struct Shades {
    pub on_dark: u32,
    pub on_light: u32,
}

/// Colors of the lanes as `0xRRGGBB`: neighbours stand apart, and a lane keeps its hue in both modes.
#[derive(Debug, PartialEq)]
pub struct LaneColors {
    pub on_dark: [u32; 10],
    pub on_light: [u32; 10],
}

impl Skin {
    /// Whether the desktop may show through the frame of this theme.
    pub fn is_translucent(&self) -> bool {
        self.frame_opacity < 1.0
    }

    /// How opaque its frame is with the transparency chosen, in percent.
    pub fn opacity_at(&self, transparency: Option<u8>) -> f32 {
        match transparency {
            Some(percent) if self.is_translucent() => {
                1.0 - f32::from(percent.min(MAX_TRANSPARENCY)) / 100.0
            }
            _ => self.frame_opacity,
        }
    }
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
    palette: include_str!("../../assets/themes/lagon.json"),
    frame_opacity: 0.72,
    gutter: 8.0,
    pane_radius: 14.0,
    panel_radius: 10.0,
    row_radius: 8.0,
    text: 13.0,
    tab_bar_height: 46.0,
    toolbar_height: 52.0,
    ref_row: 28.0,
    file_row: 30.0,
    commit_row: 31.0,
    lane_width: 20.0,
    line_width: 2.0,
    node: 22.0,
    band_opacity: 0.0,
    link_opacity: 0.0,
    bar_opacity: 0.0,
    label_opacity: 0.22,
    selection: Shades {
        on_dark: 0x1C4A86,
        on_light: 0xD5E7FF,
    },
    lanes: LaneColors {
        on_dark: [
            0x4DA3FF, 0xFF9466, 0x62CF74, 0xCF8FF5, 0xFFCC4A, 0x52D0CB, 0xFF85A8, 0x9FADFF,
            0xC0DD5C, 0xE5A868,
        ],
        on_light: [
            0x0A6FE0, 0xCC4C12, 0x23803A, 0x9240C4, 0x956200, 0x0B7A78, 0xC2185B, 0x4E5BC7,
            0x5A7A10, 0xA0522D,
        ],
    },
};
