use fluxio_app::model::skin::LAGON;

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
    for color in LAGON.lanes.on_dark {
        assert!(contrast(color, 0x0A0A0A) >= 3.0, "{color:06X} on dark");
    }
    for color in LAGON.lanes.on_light {
        assert!(contrast(color, 0xFFFFFF) >= 3.0, "{color:06X} on light");
    }
}

#[test]
fn each_mode_has_its_own_lane_colors_and_they_cycle() {
    let lanes = &LAGON.lanes;
    for lane in 0..10 {
        assert_eq!(lanes.color(lane, true), lanes.on_dark[lane]);
        assert_eq!(lanes.color(lane, false), lanes.on_light[lane]);
        assert_eq!(lanes.color(lane + 10, true), lanes.on_dark[lane]);
    }
}
