mod common;

use common::open_demo;
use fluxio_app::model::skin::{LAGON, LaneColors, Skin};
use fluxio_app::ui::theme::{apply_skin, lane_hsla, rgb_hex, skin};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Pixels, TestAppContext, px};

/// A theme that shares no size and no lane color with the default one.
static OTHER: Skin = Skin {
    tab_bar_height: 40.0,
    toolbar_height: 60.0,
    ref_row: 32.0,
    file_row: 34.0,
    commit_row: 45.0,
    lane_width: 26.0,
    line_width: 3.0,
    node: 26.0,
    band_opacity: 0.3,
    label_opacity: 1.0,
    lanes: LaneColors {
        on_dark: [0x4DA3FF; 10],
        on_light: [0x0A63D6; 10],
    },
};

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
