//! The columns of the commit list scroll sideways when they do not fit.

mod common;

use common::{open_demo, resize};
use fluxio_app::settings::Column;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, ElementId, Entity, Modifiers, Pixels, ScrollDelta,
    TestAppContext, point, px,
};

fn bounds(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Bounds<Pixels> {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

/// The demo with every column, in a window of this size.
fn open(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<RepoView>) {
    let (dir, _demo, handle, view) = open_demo(cx);
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            let shown = view.columns();
            for column in [Column::Author, Column::Date, Column::Sha] {
                if !shown.shows(column) {
                    view.toggle_column(column, cx);
                }
            }
        })
    });
    resize(cx, handle, width, height);
    // The list knows its width after a first frame.
    bounds(cx, handle, "commit-header");
    cx.run_until_parked();
    (dir, handle, view)
}

fn wheel(cx: &mut TestAppContext, handle: AnyWindowHandle, x: f32, y: f32, keys: Modifiers) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.change_modifiers(keys, cx);
        let delta = ScrollDelta::Pixels(point(px(x), px(y)));
        window.scroll("commit-scroll", delta, cx);
        window.change_modifiers(Modifiers::default(), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, key: &str) {
    cx.update_window(handle, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[gpui_kit::test]
fn a_sideways_wheel_moves_the_titles_and_the_rows_together(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 860., 560.);
    let title = bounds(cx, handle, "header-message").origin;
    let cell = bounds(cx, handle, ("commit-message", 2usize)).origin;
    wheel(cx, handle, -50., 0., Modifiers::default());
    let moved = point(px(-50.), px(0.));
    assert_eq!(bounds(cx, handle, "header-message").origin, title + moved);
    let after = bounds(cx, handle, ("commit-message", 2usize)).origin;
    assert_eq!(after, cell + moved);
}

#[gpui_kit::test]
fn shift_turns_the_wheel_sideways(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 860., 560.);
    let before = bounds(cx, handle, ("commit-message", 2usize)).origin;
    wheel(cx, handle, 0., -50., shift());
    let after = bounds(cx, handle, ("commit-message", 2usize)).origin;
    assert_eq!(after, before + point(px(-50.), px(0.)));
}

#[gpui_kit::test]
fn the_columns_stop_at_both_ends(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 860., 560.);
    let start = bounds(cx, handle, "header-refs").left();
    wheel(cx, handle, -5000., 0., Modifiers::default());
    let button = bounds(cx, handle, "columns-menu");
    let last = bounds(cx, handle, "header-sha");
    assert!(last.right() <= button.left(), "{last:?} under {button:?}");
    assert!(last.right() > button.left() - px(16.), "{last:?} too far");
    wheel(cx, handle, 5000., 0., Modifiers::default());
    assert_eq!(bounds(cx, handle, "header-refs").left(), start);
}

#[gpui_kit::test]
fn columns_that_fit_do_not_move(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 1900., 560.);
    let before = bounds(cx, handle, "header-message");
    wheel(cx, handle, -50., 0., Modifiers::default());
    assert_eq!(bounds(cx, handle, "header-message"), before);
}

#[gpui_kit::test]
fn a_wider_window_brings_the_columns_back(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 860., 560.);
    wheel(cx, handle, -5000., 0., Modifiers::default());
    resize(cx, handle, 1900., 560.);
    bounds(cx, handle, "commit-header");
    cx.run_until_parked();
    let list = bounds(cx, handle, "commit-header").left();
    assert_eq!(bounds(cx, handle, "header-refs").left(), list);
}

#[gpui_kit::test]
fn the_keys_scroll_the_columns(cx: &mut TestAppContext) {
    let (_dir, handle, view) = open(cx, 860., 560.);
    let before = bounds(cx, handle, "header-message").left();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("commit-message", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let selected = cx.update(|cx| view.read(cx).selected_row());
    press(cx, handle, "shift-right");
    assert!(bounds(cx, handle, "header-message").left() < before);
    press(cx, handle, "shift-left");
    assert_eq!(bounds(cx, handle, "header-message").left(), before);
    assert_eq!(cx.update(|cx| view.read(cx).selected_row()), selected);
}

#[gpui_kit::test]
fn an_edge_still_resizes_its_column_once_scrolled(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open(cx, 860., 560.);
    wheel(cx, handle, -40., 0., Modifiers::default());
    for (by, change) in [(-20., -20.), (20., 0.)] {
        let before = bounds(cx, handle, "header-refs");
        let edge = bounds(cx, handle, "resize-refs").center();
        assert!(
            (edge.x - before.right()).abs() <= px(1.),
            "{edge:?} {before:?}"
        );
        cx.update_window(handle, |_, window, cx| {
            window.drag(edge, point(edge.x + px(by), edge.y), cx);
        })
        .unwrap();
        cx.run_until_parked();
        let after = bounds(cx, handle, "header-refs").size.width;
        assert!(
            (after - before.size.width - px(change)).abs() <= px(1.),
            "{by}: {before:?} {after:?}"
        );
    }
}
