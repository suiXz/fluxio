/// Lane colors: warm and cool hues alternate so that neighbouring lanes stand apart.
pub const LANE_COLORS: [u32; 10] = [
    0x5AA9E6, 0xF28C6B, 0x7BC47F, 0xC792EA, 0xF2C14E, 0x4FC1B9, 0xE8739A, 0x9AA8F0, 0xB5D35A,
    0xD99A5B,
];

/// Color of a lane, as `0xRRGGBB`; it depends only on the lane index.
pub fn lane_color(lane: usize) -> u32 {
    LANE_COLORS[lane % LANE_COLORS.len()]
}
