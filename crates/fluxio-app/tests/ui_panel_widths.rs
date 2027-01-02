mod common;

use common::{open_demo, resize};
use fluxio_app::model::panel_widths::MIN_ROOM;
use fluxio_app::ui::shell::MIN_WINDOW;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Bounds, Pixels, TestAppContext, point, px};

const REFS: &str = "refs-panel";
const DETAIL: &str = "detail-panel";

fn bounds(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> Bounds<Pixels> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

fn width(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> f32 {
    bounds(cx, handle, id).size.width.as_f32()
}

/// Drags the edge at `x` sideways.
fn drag(cx: &mut TestAppContext, handle: AnyWindowHandle, x: Pixels, by: f32) {
    cx.update_window(handle, |_, window, cx| {
        let from = point(x, px(400.));
        window.drag(from, point(x + px(by), from.y), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// The right panel ends inside the window.
fn assert_not_cut(cx: &mut TestAppContext, handle: AnyWindowHandle, window_width: f32) {
    let right = bounds(cx, handle, DETAIL).right();
    assert!(right <= px(window_width), "{right:?} > {window_width}");
}

#[gpui_kit::test]
fn the_side_panels_keep_their_width_when_the_window_changes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let (refs, detail) = (width(cx, handle, REFS), width(cx, handle, DETAIL));
    for window_width in [1000., 2200., 1500.] {
        resize(cx, handle, window_width, 800.);
        assert!(
            (width(cx, handle, REFS) - refs).abs() <= 1.,
            "{window_width}"
        );
        assert!(
            (width(cx, handle, DETAIL) - detail).abs() <= 1.,
            "{window_width}"
        );
        assert_not_cut(cx, handle, window_width);
    }
}

#[gpui_kit::test]
fn the_right_panel_cannot_be_dragged_until_it_is_unreadable(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let before = width(cx, handle, DETAIL);
    let edge = bounds(cx, handle, DETAIL).left();
    drag(cx, handle, edge, 600.);
    let after = width(cx, handle, DETAIL);
    assert!(after < before, "the edge was not dragged");
    assert!(after >= 280., "{after}");
    assert_not_cut(cx, handle, 1500.);
}

#[gpui_kit::test]
fn the_left_panel_cannot_be_dragged_until_it_is_unreadable(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let first = width(cx, handle, REFS);
    let edge = bounds(cx, handle, REFS).right();
    drag(cx, handle, edge, 100.);
    assert!((width(cx, handle, REFS) - first - 100.).abs() <= 1.);
    let edge = bounds(cx, handle, REFS).right();
    drag(cx, handle, edge, -600.);
    let after = width(cx, handle, REFS);
    assert!((230. ..first + 50.).contains(&after), "{after}");
}

#[gpui_kit::test]
fn a_panel_made_wide_gives_way_in_a_small_window_and_comes_back(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let edge = bounds(cx, handle, DETAIL).left();
    drag(cx, handle, edge, -250.);
    let wide = width(cx, handle, DETAIL);
    assert!(wide > 500., "{wide}");

    resize(cx, handle, 900., 800.);
    assert!(width(cx, handle, DETAIL) < wide);
    assert_not_cut(cx, handle, 900.);

    resize(cx, handle, 1500., 800.);
    assert!((width(cx, handle, DETAIL) - wide).abs() <= 1.);
}

#[gpui_kit::test]
fn widening_the_left_panel_never_pushes_the_right_one_out(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1100., 800.);
    let edge = bounds(cx, handle, REFS).right();
    drag(cx, handle, edge, 700.);
    assert!(width(cx, handle, DETAIL) >= 280.);
    assert_not_cut(cx, handle, 1100.);
}

#[gpui_kit::test]
fn what_the_narrowest_panels_hold_is_not_cut(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let edge = bounds(cx, handle, REFS).right();
    drag(cx, handle, edge, -600.);
    let edge = bounds(cx, handle, DETAIL).left();
    drag(cx, handle, edge, 600.);
    for (panel, held) in [
        (REFS, "pick-merged"),
        (REFS, "section-count:Local"),
        (DETAIL, "detail-hash"),
        (DETAIL, "files-as-tree"),
    ] {
        let (panel, held) = (bounds(cx, handle, panel), bounds(cx, handle, held));
        assert!(held.right() <= panel.right(), "{held:?} leaves {panel:?}");
        assert!(held.size.height <= px(32.), "{held:?} is on several lines");
    }
}

#[gpui_kit::test]
fn the_smallest_window_shows_everything(cx: &mut TestAppContext) {
    assert!(MIN_WINDOW.width >= px(MIN_ROOM + 16.));
    let (_dir, _demo, handle, _view) = open_demo(cx);
    let (width, height) = (MIN_WINDOW.width.as_f32(), MIN_WINDOW.height.as_f32());
    resize(cx, handle, width, height);
    for id in ["detail-panel", "pull-menu", "stash-pop"] {
        let shown = bounds(cx, handle, id);
        assert!(
            shown.left() >= px(0.) && shown.right() <= px(width),
            "{id}: {shown:?}"
        );
    }
    let list = bounds(cx, handle, "commit-list");
    assert!(
        list.size.width >= px(300.) && list.size.height >= px(300.),
        "{list:?}"
    );
}

#[gpui_kit::test]
fn the_name_of_the_branch_outlives_the_one_it_follows(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    resize(cx, handle, 1500., 800.);
    let whole = width(cx, handle, "toolbar-branch");
    resize(cx, handle, 700., 560.);
    assert!(width(cx, handle, "toolbar-upstream") < 100.);
    let left = width(cx, handle, "toolbar-branch");
    assert!((left - whole).abs() <= 1., "{left} != {whole}");
}
