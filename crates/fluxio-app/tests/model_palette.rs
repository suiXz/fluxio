use fluxio_app::model::palette::{LANE_COLORS, LIGHT_LANE_COLORS, lane_color};

/// WCAG relative luminance of a `0xRRGGBB` color.
fn luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let c = f64::from((color >> shift) & 0xFF) / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast(a: u32, b: u32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn lane_colors_stand_out_on_their_background() {
    for color in LANE_COLORS {
        assert!(contrast(color, 0x0A0A0A) >= 3.0, "{color:06X} on dark");
    }
    for color in LIGHT_LANE_COLORS {
        assert!(contrast(color, 0xFFFFFF) >= 3.0, "{color:06X} on light");
    }
}

#[test]
fn each_mode_has_its_own_palette() {
    assert_eq!(LIGHT_LANE_COLORS.len(), LANE_COLORS.len());
    for lane in 0..LANE_COLORS.len() {
        assert_eq!(lane_color(lane, true), LANE_COLORS[lane]);
        assert_eq!(lane_color(lane, false), LIGHT_LANE_COLORS[lane]);
    }
}
