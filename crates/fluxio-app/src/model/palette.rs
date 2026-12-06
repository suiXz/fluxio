/// Lane colors: warm and cool hues alternate so that neighbouring lanes stand apart.
pub const LANE_COLORS: [u32; 10] = [
    0x5AA9E6, 0xF28C6B, 0x7BC47F, 0xC792EA, 0xF2C14E, 0x4FC1B9, 0xE8739A, 0x9AA8F0, 0xB5D35A,
    0xD99A5B,
];

/// The same hues, darker, for a light background.
pub const LIGHT_LANE_COLORS: [u32; 10] = [
    0x1F6FB5, 0xC4501F, 0x2E7D32, 0x8E44AD, 0x9A6B00, 0x0F7C75, 0xC2185B, 0x4E5BC7, 0x5F7F12,
    0xA0522D,
];

/// Color of a lane, as `0xRRGGBB`, for a dark or a light background.
pub fn lane_color(lane: usize, dark: bool) -> u32 {
    let palette = if dark {
        &LANE_COLORS
    } else {
        &LIGHT_LANE_COLORS
    };
    palette[lane % palette.len()]
}
