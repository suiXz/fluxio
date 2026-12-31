mod common;

use std::path::Path;
use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::model::column_widths::ColumnWidths;
use fluxio_app::settings::{Column, Settings};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, ElementId, Entity, MouseButton, Pixels, TestAppContext,
    point, px,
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

/// Drags the edge of a column sideways, from the middle of the list.
fn drag(cx: &mut TestAppContext, handle: AnyWindowHandle, edge: &'static str, by: f32) {
    let from = bounds(cx, handle, edge).center();
    cx.update_window(handle, |_, window, cx| {
        window.drag(from, point(from.x + px(by), from.y), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn show_every_column(cx: &mut TestAppContext, view: &Entity<RepoView>) {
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
}

/// A repository with one lane for each of its `count` branches.
fn open_wide(
    cx: &mut TestAppContext,
    dir: &Path,
    count: usize,
) -> (AnyWindowHandle, Entity<RepoView>) {
    let repo = dir.join("wide");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "root"]);
    for i in 0..count {
        let branch = format!("b{i}");
        git(&repo, &["switch", "-q", "-c", &branch, "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", &branch]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    open_repo(cx, reader, &repo, &dir.join("settings"))
}

#[gpui_kit::test]
fn dragging_an_edge_resizes_the_column_and_is_remembered(cx: &mut TestAppContext) {
    let (dir, _demo, handle, _view) = open_demo(cx);
    let settings = dir.path().join("settings");
    for (edge, header) in [
        ("resize-refs", "header-refs"),
        ("resize-graph", "header-graph"),
    ] {
        let before = bounds(cx, handle, header).size.width;
        drag(cx, handle, edge, 40.);
        let after = bounds(cx, handle, header).size.width;
        assert_eq!(after - before, px(40.), "{header}");
    }
    let header = bounds(cx, handle, "header-message").left();
    let cell = bounds(cx, handle, ("commit-message", 0usize)).left();
    assert!((header - cell).abs() <= px(0.5), "{header:?} != {cell:?}");

    let saved = Settings::load(&settings).column_widths;
    assert!(saved.refs.is_some() && saved.graph.is_some());
    let shown = bounds(cx, handle, "header-graph").size.width;
    assert_eq!(saved.graph.map(px), Some(shown));
}

#[gpui_kit::test]
fn an_edge_can_be_dragged_all_along_the_graph_without_choosing_a_commit(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let edge = bounds(cx, handle, "resize-graph");
    let row = bounds(cx, handle, ("commit-row", 3usize));
    assert!(edge.top() < row.top() && edge.bottom() > row.bottom());
    let selected = cx.update(|cx| view.read(cx).selected_row());
    let from = point(edge.center().x, row.center().y);
    let before = bounds(cx, handle, ("graph-cell", 3usize)).size.width;
    cx.update_window(handle, |_, window, cx| {
        window.drag(from, point(from.x + px(30.), from.y + px(5.)), cx);
    })
    .unwrap();
    let after = bounds(cx, handle, ("graph-cell", 3usize)).size.width;
    assert_eq!(after - before, px(30.));
    assert_eq!(cx.update(|cx| view.read(cx).selected_row()), selected);
}

#[gpui_kit::test]
fn a_click_on_an_edge_still_chooses_the_commit(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let edge = bounds(cx, handle, "resize-graph").center().x;
    let row = bounds(cx, handle, ("commit-row", 4usize)).center().y;
    cx.update_window(handle, |_, window, cx| {
        window.pointer_move(point(edge, row), None, cx);
        window.pointer_down(point(edge, row), MouseButton::Left, cx);
        window.pointer_up(point(edge, row), MouseButton::Left, cx);
    })
    .unwrap();
    assert_eq!(cx.update(|cx| view.read(cx).selected_row()), Some(4));
    assert_eq!(
        cx.update(|cx| view.read(cx).column_widths()),
        ColumnWidths::default()
    );
}

#[gpui_kit::test]
fn an_optional_column_grows_when_its_left_edge_goes_left(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update(|cx| view.update(cx, |view, cx| view.toggle_column(Column::Date, cx)));
    // Leaves room to the message, which would stop the edge.
    drag(cx, handle, "resize-refs", -40.);
    let before = bounds(cx, handle, "header-date");
    drag(cx, handle, "resize-date", -30.);
    let after = bounds(cx, handle, "header-date");
    assert_eq!(after.size.width - before.size.width, px(30.));
    assert_eq!(after.right(), before.right());
    let cell = bounds(cx, handle, ("commit-date", 0usize));
    assert_eq!(cell.left(), after.left());
    assert_eq!(cell.size.width, after.size.width);
}

#[gpui_kit::test]
fn every_optional_column_can_be_resized_from_a_row(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    show_every_column(cx, &view);
    // Leaves room to the message, which would stop the edge.
    common::resize(cx, handle, 1800., 800.);
    cx.run_until_parked();
    let selected = cx.update(|cx| view.read(cx).selected_row());
    for (edge, header, cell) in [
        ("resize-author", "header-author", "commit-author"),
        ("resize-date", "header-date", "commit-date"),
        ("resize-sha", "header-sha", "commit-sha"),
    ] {
        let row = bounds(cx, handle, ("commit-row", 5usize)).center().y;
        let line = bounds(cx, handle, edge);
        let before = bounds(cx, handle, header);
        // In the middle of the gap before the column.
        assert_eq!(line.center().x, before.left() - px(4.), "{edge}");
        assert!(line.top() <= before.top() && line.bottom() > row, "{edge}");
        let from = point(line.center().x, row);
        cx.update_window(handle, |_, window, cx| {
            window.drag(from, point(from.x - px(20.), from.y), cx);
        })
        .unwrap();
        cx.run_until_parked();
        let after = bounds(cx, handle, header);
        assert_eq!(after.size.width - before.size.width, px(20.), "{edge}");
        let cell = bounds(cx, handle, (cell, 5usize));
        assert_eq!(cell.left(), after.left(), "{edge}");
    }
    assert_eq!(cx.update(|cx| view.read(cx).selected_row()), selected);
}

#[gpui_kit::test]
fn a_click_on_the_edge_of_the_author_still_chooses_the_commit(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    show_every_column(cx, &view);
    let edge = bounds(cx, handle, "resize-author").center().x;
    let row = bounds(cx, handle, ("commit-row", 4usize)).center().y;
    cx.update_window(handle, |_, window, cx| {
        window.pointer_move(point(edge, row), None, cx);
        window.pointer_down(point(edge, row), MouseButton::Left, cx);
        window.pointer_up(point(edge, row), MouseButton::Left, cx);
    })
    .unwrap();
    assert_eq!(cx.update(|cx| view.read(cx).selected_row()), Some(4));
}

#[gpui_kit::test]
fn lanes_pile_up_at_the_edge_of_a_narrow_graph(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, view) = open_wide(cx, dir.path(), 8);
    let has_shadow = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(("graph-pile", 0usize)).is_some()
        })
        .unwrap()
    };
    assert!(!has_shadow(cx));

    drag(cx, handle, "resize-graph", -90.);
    assert!(has_shadow(cx));

    // Alone in the column, the pile has no lane to cover.
    drag(cx, handle, "resize-graph", -1000.);
    assert!(!has_shadow(cx));
    let rows = cx.update(|cx| view.read(cx).snapshot().unwrap().graph.len());
    let first = bounds(cx, handle, ("graph-node", 0usize)).center().x;
    for row in 0..rows {
        let cell = bounds(cx, handle, ("graph-cell", row));
        let node = bounds(cx, handle, ("graph-node", row));
        assert!((node.center().x - first).abs() <= px(0.6), "row {row}");
        assert!(node.left() >= cell.left() && node.right() <= cell.right());
    }
}

#[gpui_kit::test]
fn the_message_keeps_room_however_far_an_edge_goes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    for edge in ["resize-graph", "resize-refs"] {
        drag(cx, handle, edge, 3000.);
        let message = bounds(cx, handle, "header-message");
        let header = bounds(cx, handle, "commit-header");
        assert!(message.size.width >= px(160.), "{edge}: {message:?}");
        assert!(message.right() <= header.right(), "{edge}: {message:?}");
    }
}

#[gpui_kit::test]
fn a_double_click_gives_the_first_width_back(cx: &mut TestAppContext) {
    let (dir, _demo, handle, _view) = open_demo(cx);
    let first = bounds(cx, handle, "header-graph").size.width;
    drag(cx, handle, "resize-graph", 50.);
    cx.update_window(handle, |_, window, cx| {
        window.double_click("resize-graph", cx)
    })
    .unwrap();
    assert_eq!(bounds(cx, handle, "header-graph").size.width, first);
    let saved = Settings::load(&dir.path().join("settings")).column_widths;
    assert_eq!(saved, ColumnWidths::default());
}

#[gpui_kit::test]
fn the_drag_ends_when_the_button_was_released_elsewhere(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    let from = bounds(cx, handle, "resize-graph").center();
    let before = bounds(cx, handle, "header-graph").size.width;
    cx.update_window(handle, |_, window, cx| {
        window.pointer_move(from, None, cx);
        window.pointer_down(from, MouseButton::Left, cx);
        let moved = point(from.x + px(20.), from.y);
        window.pointer_move(moved, Some(MouseButton::Left), cx);
        window.pointer_move(point(from.x + px(90.), from.y), None, cx);
        let later = point(from.x + px(120.), from.y);
        window.pointer_move(later, Some(MouseButton::Left), cx);
    })
    .unwrap();
    let after = bounds(cx, handle, "header-graph").size.width;
    assert_eq!(after - before, px(20.));
}

#[gpui_kit::test]
fn the_column_menu_gives_every_first_width_back(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    drag(cx, handle, "resize-refs", 30.);
    drag(cx, handle, "resize-graph", 30.);
    common::choose_in_menu(cx, handle, "columns-menu", "Reset Column Widths");
    cx.run_until_parked();
    let widths = cx.update(|cx| view.read(cx).column_widths());
    assert_eq!(widths, ColumnWidths::default());
}

#[gpui_kit::test]
fn the_graph_gives_way_in_a_small_window_and_comes_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, view) = open_wide(cx, dir.path(), 8);
    let visible = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let message = bounds(cx, handle, "header-message");
        let header = bounds(cx, handle, "commit-header");
        assert!(message.size.width >= px(160.), "{message:?}");
        assert!(message.right() <= header.right(), "{message:?}");
        bounds(cx, handle, "header-graph").size.width
    };
    let whole = visible(cx);
    common::resize(cx, handle, 1000., 800.);
    assert!(visible(cx) < whole);
    common::resize(cx, handle, 1200., 800.);
    assert_eq!(visible(cx), whole);
    // Nothing was chosen on the way.
    let widths = cx.update(|cx| view.read(cx).column_widths());
    assert_eq!(widths, ColumnWidths::default());
}

#[gpui_kit::test]
fn labels_become_a_whole_icon_in_a_narrow_column(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let labelled: Vec<usize> = cx.update(|cx| {
        let snapshot = view.read(cx).snapshot().unwrap();
        (0..12)
            .filter(|&row| !snapshot.labels(row).is_empty())
            .collect()
    });
    assert!(labelled.len() > 1);
    drag(cx, handle, "resize-refs", -1000.);
    let title = bounds(cx, handle, "header-refs");
    assert_eq!(title.size.width, px(40.));
    let ids = ["label-current", "label-local", "label-remote", "label-tag"];
    for row in labelled {
        let label = bounds(cx, handle, ("ref-label", row));
        let icons: Vec<Bounds<Pixels>> = cx
            .update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                ids.iter()
                    .filter_map(|&id| window.try_find((id, row)))
                    .map(|icon| icon.bounds())
                    .collect()
            })
            .unwrap();
        let [icon] = icons[..] else {
            panic!("row {row}: {} icons", icons.len());
        };
        let off = (icon.center().x - label.center().x).abs();
        assert!(off <= px(0.6), "row {row}: {icon:?} in {label:?}");
        assert!(icon.left() > label.left() && icon.right() < label.right());
        assert!(label.right() <= title.right());
    }
}
