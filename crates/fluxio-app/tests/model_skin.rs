use fluxio_app::model::skin::{
    CLEAREST_FRAME, LAGON, LabelStyle, MAX_TRANSPARENCY, Skin, quiet_text_boost,
};
use fluxio_app::settings::SkinName;

fn skins() -> [&'static Skin; SkinName::ALL.len()] {
    SkinName::ALL.map(SkinName::skin)
}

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
    for skin in skins() {
        for (mode, lanes) in [("dark", skin.lanes.on_dark), ("light", skin.lanes.on_light)] {
            let page = over(token(skin, mode, "background"), 0);
            for color in lanes {
                let ratio = contrast(color, page);
                // Filled nodes are read by the ink on them, not by a thin ring.
                let enough = if skin.lane_ink.is_some() { 1.4 } else { 3.0 };
                assert!(
                    ratio >= enough,
                    "{color:06X}, {}, {mode}: {ratio:.2}",
                    skin.name
                );
            }
        }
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

/// One color of the palette as red, green, blue and opacity, from 0 to 1.
fn token(skin: &Skin, mode: &str, name: &str) -> [f64; 4] {
    let palette: serde_json::Value = serde_json::from_str(skin.palette).unwrap();
    let themes = palette["themes"].as_array().unwrap();
    let theme = themes.iter().find(|theme| theme["mode"] == mode).unwrap();
    let text = theme["colors"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no {name}"));
    let digits = format!("{:f<8}", &text[1..]);
    let color = u32::from_str_radix(&digits, 16).unwrap();
    [24, 16, 8, 0].map(|shift| f64::from((color >> shift) & 0xFF) / 255.0)
}

/// `top` laid on an opaque color.
fn over(top: [f64; 4], bottom: u32) -> u32 {
    let mixed = [(0, 16), (1, 8), (2, 0)].map(|(i, shift)| {
        let under = f64::from((bottom >> shift) & 0xFF);
        let color = top[i] * 255.0 * top[3] + under * (1.0 - top[3]);
        (color.round() as u32) << shift
    });
    mixed.iter().sum()
}

#[test]
fn texts_are_readable_on_every_surface_of_both_modes() {
    let modes = skins().into_iter().flat_map(|skin| {
        [
            (skin, "dark", skin.selection.on_dark),
            (skin, "light", skin.selection.on_light),
        ]
    });
    for (skin, mode, selection) in modes {
        let theme = skin.name;
        let opaque = |name: &str| over(token(skin, mode, name), 0);
        let page = opaque("background");
        let surfaces = [
            ("background", page),
            ("sidebar", opaque("sidebar.background")),
            ("frame", opaque("title_bar.background")),
            ("popover", opaque("popover.background")),
        ];
        let inks = [
            "foreground",
            "muted.foreground",
            "link",
            "success.background",
            "warning.background",
            "danger.background",
        ];
        for (surface, under) in surfaces {
            for ink in inks {
                let ratio = contrast(over(token(skin, mode, ink), under), under);
                assert!(
                    ratio >= 4.5,
                    "{ink} on {surface}, {theme}, {mode}: {ratio:.2}"
                );
            }
        }
        let field = over(
            token(skin, mode, "muted.background"),
            opaque("title_bar.background"),
        );
        let ratio = contrast(opaque("muted.foreground"), field);
        assert!(
            ratio >= 4.5,
            "placeholder of a field, {theme}, {mode}: {ratio:.2}"
        );
        // The quieter text of a selected row is the normal one at 80 %.
        let mut quiet = token(skin, mode, "foreground");
        quiet[3] = 0.8;
        let ratio = contrast(over(quiet, selection), selection);
        assert!(ratio >= 4.5, "selected row, {theme}, {mode}: {ratio:.2}");
        let button = contrast(opaque("primary.foreground"), opaque("primary.background"));
        assert!(button >= 4.5, "main button, {theme}, {mode}: {button:.2}");
    }
}

#[test]
fn the_label_of_the_current_branch_is_readable() {
    let tinted = |skin: &&Skin| skin.labels == LabelStyle::Tinted && skin.lane_ink.is_none();
    for skin in skins().into_iter().filter(tinted) {
        for (mode, lanes) in [("dark", skin.lanes.on_dark), ("light", skin.lanes.on_light)] {
            let ink = over(token(skin, mode, "background"), 0);
            for color in lanes {
                assert!(contrast(ink, color) >= 4.5, "{color:06X}, {}", skin.name);
            }
        }
    }
}

#[test]
fn what_is_laid_on_a_strong_color_is_readable() {
    for skin in skins() {
        if let Some(vivid) = skin.vivid {
            assert!(contrast(vivid.ink, vivid.fill) >= 4.5, "{}", skin.name);
        }
        let Some(ink) = skin.lane_ink else {
            continue;
        };
        for (mode, lanes) in [("dark", skin.lanes.on_dark), ("light", skin.lanes.on_light)] {
            let page = over(token(skin, mode, "background"), 0);
            let quiet = over(token(skin, mode, "muted.foreground"), 0);
            for color in lanes {
                assert!(contrast(ink, color) >= 4.5, "{color:06X}, {}", skin.name);
                let band = |opacity: f32| {
                    let [r, g, b] =
                        [16, 8, 0].map(|shift| f64::from((color >> shift) & 0xFF) / 255.0);
                    over([r, g, b, f64::from(opacity)], page)
                };
                let ratio = contrast(quiet, band(skin.band_opacity));
                assert!(ratio >= 4.5, "row {color:06X}, {mode}: {ratio:.2}");
                // The quieter text of a selected row is the normal one at 80 %.
                let chosen = band(skin.selected_band_opacity);
                let mut text = token(skin, mode, "foreground");
                text[3] = 0.8;
                let ratio = contrast(over(text, chosen), chosen);
                assert!(ratio >= 4.5, "selected {color:06X}, {mode}: {ratio:.2}");
            }
        }
    }
}

#[test]
fn texts_of_the_frame_are_readable_on_any_desktop() {
    for opacity in [1.0, 0.8, LAGON.frame_opacity, CLEAREST_FRAME] {
        for (mode, desktop) in [("dark", 0xFFFFFF), ("light", 0x000000)] {
            let mut frame = token(&LAGON, mode, "title_bar.background");
            frame[3] = f64::from(opacity);
            let under = over(frame, desktop);
            let normal = token(&LAGON, mode, "foreground");
            let ratio = contrast(over(normal, under), under);
            assert!(ratio >= 4.5, "normal, {mode}, {opacity}: {ratio:.2}");
            let mut boost = normal;
            boost[3] = f64::from(quiet_text_boost(opacity));
            let quiet = over(boost, over(token(&LAGON, mode, "muted.foreground"), 0));
            let ratio = contrast(quiet, under);
            assert!(ratio >= 4.5, "quiet, {mode}, {opacity}: {ratio:.2}");
        }
    }
}

#[test]
fn an_opaque_frame_keeps_its_quiet_text() {
    assert_eq!(quiet_text_boost(1.0), 0.0);
    assert_eq!(quiet_text_boost(CLEAREST_FRAME), 1.0);
    assert_eq!(quiet_text_boost(0.0), 1.0);
}

#[test]
fn the_clearest_frame_is_the_end_of_the_slider() {
    let end = LAGON.opacity_at(Some(MAX_TRANSPARENCY));
    assert!((end - CLEAREST_FRAME).abs() < 0.001);
    assert_eq!(LAGON.opacity_at(None), LAGON.frame_opacity);
}
