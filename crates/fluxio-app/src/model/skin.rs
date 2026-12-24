//! What a theme (Lagon, Galet, Récif) decides: sizes in pixels at 100 % zoom, and colors.

/// The look of the interface, given as values: views read them and never ask which theme it is.
#[derive(Debug, PartialEq)]
pub struct Skin {
    /// Shown as it is in every language.
    pub name: &'static str,
    /// Colors and font of both modes, in the theme format of GPUI Kit.
    pub palette: &'static str,
    /// How opaque the frame is where the system blurs what is behind the window.
    pub frame_opacity: f32,
    /// Space between the content pane and the edges of the window.
    pub gutter: f32,
    /// Space around the right panel; without any, a line separates it from the graph.
    pub panel_gap: f32,
    pub pane_radius: f32,
    /// Corners of what is laid over or inside a panel: a dialog, a box of settings.
    pub card_radius: f32,
    pub panel_radius: f32,
    /// Corners of a row, a tab or a small button.
    pub row_radius: f32,
    /// Corners of the buttons and of the labels of the graph.
    pub button_radius: f32,
    pub label_radius: f32,
    pub labels: LabelStyle,
    pub actions: ActionStyle,
    /// Size of the name of the branch, before the actions.
    pub place_text: f32,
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
    /// Strength of the lane color behind a row, from its node to its end; 0 is no band.
    pub band_opacity: f32,
    /// The same once the row is selected: with a band, nothing else shows it.
    pub selected_band_opacity: f32,
    /// Summaries of the commits in semi-bold.
    pub strong_messages: bool,
    /// Ink on the color of a lane, for a theme that fills the nodes; they are rings otherwise.
    pub lane_ink: Option<u32>,
    /// A strong color behind the tabs, the actions and the current branch.
    pub vivid: Option<Vivid>,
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

/// How the label of a branch or a tag is drawn in the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelStyle {
    /// Filled with the color of its lane.
    Tinted,
    /// A thin border, and a dot of the color of its lane.
    Outlined,
}

/// How the actions at the top right are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionStyle {
    /// Grouped, all alike.
    Capsules,
    /// Side by side; Push stands out.
    Flat,
    /// The same, each on a block of its own.
    Blocks,
}

/// A strong color and the ink on it, as `0xRRGGBB`, the same in both modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vivid {
    pub fill: u32,
    pub ink: u32,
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

    /// Whether the color of its lane is behind each commit.
    pub fn has_bands(&self) -> bool {
        self.band_opacity > 0.0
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

/// Rounder than any button is high.
const PILL: f32 = 999.0;

/// The default theme.
pub static LAGON: Skin = Skin {
    name: "Lagon",
    palette: include_str!("../../assets/themes/lagon.json"),
    frame_opacity: 0.72,
    gutter: 8.0,
    panel_gap: 8.0,
    pane_radius: 14.0,
    card_radius: 14.0,
    panel_radius: 10.0,
    row_radius: 8.0,
    button_radius: PILL,
    label_radius: PILL,
    labels: LabelStyle::Tinted,
    actions: ActionStyle::Capsules,
    place_text: 15.0,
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
    selected_band_opacity: 0.0,
    strong_messages: false,
    lane_ink: None,
    vivid: None,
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

/// Calm: warm grays, only the graph has colors.
pub static GALET: Skin = Skin {
    name: "Galet",
    palette: include_str!("../../assets/themes/galet.json"),
    frame_opacity: 1.0,
    gutter: 8.0,
    panel_gap: 0.0,
    pane_radius: 10.0,
    card_radius: 10.0,
    panel_radius: 0.0,
    row_radius: 6.0,
    button_radius: 7.0,
    label_radius: 5.0,
    labels: LabelStyle::Outlined,
    actions: ActionStyle::Flat,
    place_text: 14.0,
    text: 13.0,
    tab_bar_height: 42.0,
    toolbar_height: 46.0,
    ref_row: 27.0,
    file_row: 28.0,
    commit_row: 30.0,
    lane_width: 18.0,
    line_width: 1.6,
    node: 20.0,
    band_opacity: 0.0,
    selected_band_opacity: 0.0,
    strong_messages: false,
    lane_ink: None,
    vivid: None,
    link_opacity: 0.0,
    bar_opacity: 0.0,
    label_opacity: 0.0,
    selection: Shades {
        on_dark: 0x2C2B29,
        on_light: 0xEFEDEA,
    },
    lanes: LaneColors {
        on_dark: [
            0x6EA8DC, 0xE0906F, 0x84B886, 0xB795D6, 0xD9B559, 0x62B5AE, 0xD98CA3, 0x9AA5DC,
            0xAFC06C, 0xC9A27A,
        ],
        on_light: [
            0x3B7AB3, 0xBD5C36, 0x4A8550, 0x855AA8, 0x94700F, 0x2A817B, 0xB04A6B, 0x5C67B0,
            0x66802A, 0x96613A,
        ],
    },
};

/// Lively: strong colors, the graph comes first.
pub static RECIF: Skin = Skin {
    name: "Récif",
    palette: include_str!("../../assets/themes/recif.json"),
    frame_opacity: 1.0,
    gutter: 0.0,
    panel_gap: 12.0,
    pane_radius: 0.0,
    card_radius: 16.0,
    panel_radius: 20.0,
    row_radius: 10.0,
    button_radius: 14.0,
    label_radius: 7.0,
    labels: LabelStyle::Tinted,
    actions: ActionStyle::Blocks,
    place_text: 28.0,
    text: 13.0,
    tab_bar_height: 46.0,
    toolbar_height: 62.0,
    ref_row: 31.0,
    file_row: 34.0,
    commit_row: 34.0,
    lane_width: 23.0,
    line_width: 3.0,
    node: 28.0,
    band_opacity: 0.14,
    selected_band_opacity: 0.34,
    strong_messages: true,
    lane_ink: Some(0x1D0F09),
    vivid: Some(Vivid {
        fill: 0xFF7F5C,
        ink: 0x1D0F09,
    }),
    link_opacity: 0.0,
    bar_opacity: 0.0,
    label_opacity: 1.0,
    selection: Shades {
        on_dark: 0x3A2D27,
        on_light: 0xF5DCD1,
    },
    lanes: LaneColors {
        on_dark: [
            0x4FB0FF, 0xFF9D5C, 0x5FD67E, 0xD08BFF, 0xFFD23F, 0x35D6CB, 0xFF8FB1, 0x9DB2FF,
            0xB8DC4F, 0xF0B27A,
        ],
        on_light: [
            0x4FB0FF, 0xFF9D5C, 0x5FD67E, 0xC98BFA, 0xFFCB2E, 0x35D0C6, 0xFF8FB1, 0x9DB2FF,
            0xB1D645, 0xE8A86E,
        ],
    },
};
