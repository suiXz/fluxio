mod common;

use common::open_demo;
use fluxio_app::model::skin::{
    ActionStyle, GALET, LAGON, LabelStyle, LaneColors, RECIF, Shades, Skin,
};
use fluxio_app::settings::{Appearance, SkinName};
use fluxio_app::ui::shell::header;
use fluxio_app::ui::theme::{apply_appearance, apply_skin, lane_hsla, preview, rgb_hex, skin};
use gpui_kit::component::ActiveTheme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Pixels, TestAppContext, px};

const LAGON_PALETTE: &str = include_str!("../assets/themes/lagon.json");

/// A theme that shares no size and no lane color with the default one.
static OTHER: Skin = Skin {
    name: "Other",
    palette: LAGON_PALETTE,
    frame_opacity: 1.0,
    gutter: 4.0,
    panel_gap: 4.0,
    pane_radius: 2.0,
    card_radius: 2.0,
    panel_radius: 2.0,
    row_radius: 2.0,
    button_radius: 2.0,
    label_radius: 2.0,
    labels: LabelStyle::Tinted,
    actions: ActionStyle::Capsules,
    place_text: 15.0,
    text: 14.0,
    tab_bar_height: 40.0,
    toolbar_height: 60.0,
    ref_row: 32.0,
    file_row: 34.0,
    commit_row: 45.0,
    lane_width: 26.0,
    line_width: 3.0,
    node: 26.0,
    band_opacity: 0.3,
    selected_band_opacity: 0.5,
    strong_messages: false,
    lane_ink: None,
    vivid: None,
    link_opacity: 0.6,
    bar_opacity: 1.0,
    label_opacity: 1.0,
    selection: Shades {
        on_dark: 0x333333,
        on_light: 0xDDDDDD,
    },
    lanes: LaneColors {
        on_dark: [0x4DA3FF; 10],
        on_light: [0x0A63D6; 10],
    },
};

fn row_of(
    cx: &mut TestAppContext,
    view: &gpui_kit::Entity<fluxio_app::ui::repo_view::RepoView>,
    summary: &str,
) -> usize {
    cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .position(|c| c.summary == summary)
            .unwrap()
    })
}

fn height(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<ElementId>) -> Pixels {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().size.height
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_window_starts_with_lagon(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update(|cx| assert_eq!(skin(cx), &LAGON));
    assert_eq!(
        height(cx, handle, ("commit-row", 0usize)),
        px(LAGON.commit_row)
    );
}

#[gpui_kit::test]
fn an_open_repository_takes_the_sizes_and_colors_of_another_theme(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    height(cx, handle, "toolbar");
    cx.update(|cx| apply_skin(&OTHER, cx));
    assert_eq!(height(cx, handle, "toolbar"), px(60.));
    assert_eq!(height(cx, handle, ("commit-row", 0usize)), px(45.));
    assert_eq!(height(cx, handle, ("graph-cell", 0usize)), px(45.));
    // Rows follow each other: the list knows their new height too.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let first = window.find(("commit-row", 0usize)).bounds();
        let second = window.find(("commit-row", 1usize)).bounds();
        assert_eq!(second.top() - first.top(), px(45.));
        let author = (0..10usize)
            .map(|row| window.find(("graph-node", row)))
            .find(|node| node.label() == Some("AM"))
            .expect("a commit of Alice Martin");
        assert_eq!(author.bounds().size.height, px(26.));
    })
    .unwrap();
    cx.update(|cx| assert_eq!(lane_hsla(3, cx), rgb_hex(0x4DA3FF)));
}

#[gpui_kit::test]
fn a_theme_may_link_a_label_to_its_node(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let report = row_of(cx, &view, "Report polish");
    let plain = row_of(cx, &view, "Fix date format");
    let link = |cx: &mut TestAppContext, row: usize| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let node = window.find(("graph-node", row)).bounds();
            let link = window.try_find(("label-link", row))?;
            Some((link.bounds().right() - node.center().x).abs())
        })
        .unwrap()
    };
    assert_eq!(link(cx, report), None);
    cx.update(|cx| apply_skin(&OTHER, cx));
    let gap = link(cx, report).expect("a line to the node");
    assert!(gap <= px(1.), "link ends {gap:?} away from the node");
    assert_eq!(link(cx, plain), None);
}

#[gpui_kit::test]
fn the_colors_of_the_theme_reach_both_modes(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, _view) = open_demo(cx);
    for (mode, background) in [(Appearance::Dark, 0x1D1D1F), (Appearance::Light, 0xFFFFFF)] {
        cx.update(|cx| {
            apply_appearance(mode, cx);
            assert_eq!(cx.theme().background, rgb_hex(background));
            // The editor of the conflicts has its own colors.
            assert_eq!(
                cx.theme().highlight_theme.appearance.is_dark(),
                mode == Appearance::Dark
            );
            assert!(cx.theme().highlight_theme.style("keyword").is_some());
        });
    }
}

#[gpui_kit::test]
fn the_font_of_a_theme_leaves_with_it(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, _view) = open_demo(cx);
    cx.update(|cx| {
        let system = cx.theme().font_family.clone();
        apply_skin(&GALET, cx);
        assert_eq!(cx.theme().font_family, "Geist");
        apply_skin(&LAGON, cx);
        assert_eq!(cx.theme().font_family, system);
    });
}

#[gpui_kit::test]
fn every_theme_draws_the_repository_in_both_modes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    for name in SkinName::ALL {
        for mode in [Appearance::Dark, Appearance::Light] {
            cx.update(|cx| {
                apply_skin(name.skin(), cx);
                apply_appearance(mode, cx);
                assert!(preview(name.skin(), mode == Appearance::Dark).is_some());
            });
            let row = height(cx, handle, ("commit-row", 0usize));
            assert_eq!(row, px(name.skin().commit_row));
            let toolbar = height(cx, handle, "toolbar");
            assert_eq!(toolbar, px(name.skin().toolbar_height));
        }
    }
}

#[gpui_kit::test]
fn galet_outlines_its_labels_with_a_dot_of_their_lane(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Report polish");
    let dot = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(("label-dot", row)).is_some()
        })
        .unwrap()
    };
    assert!(!dot(cx));
    cx.update(|cx| apply_skin(&GALET, cx));
    assert!(dot(cx));
}

#[gpui_kit::test]
fn a_row_carries_the_color_of_its_lane_from_its_node_to_its_end(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Report polish");
    let band = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let line = window.find(("commit-row", row)).bounds();
            let node = window.find(("graph-node", row)).bounds();
            let band = window.try_find(("lane-band", row))?.bounds();
            assert!((band.left() - node.center().x).abs() <= px(1.));
            assert!((band.right() - line.right()).abs() <= px(1.));
            Some(())
        })
        .unwrap()
    };
    assert_eq!(band(cx), None);
    cx.update(|cx| apply_skin(&RECIF, cx));
    assert_eq!(band(cx), Some(()));
}

#[gpui_kit::test]
fn a_strong_color_sits_under_the_tabs_and_the_actions(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, _view) = open_demo(cx);
    cx.update(|cx| {
        assert_eq!(header(cx).fill, None);
        assert_eq!(header(cx).ink, cx.theme().foreground);
        apply_skin(&RECIF, cx);
        assert_eq!(header(cx).fill, Some(rgb_hex(0xFF7F5C)));
        assert_eq!(header(cx).ink, rgb_hex(0x1D0F09));
    });
}
