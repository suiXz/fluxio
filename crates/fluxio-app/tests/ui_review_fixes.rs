mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use futures::channel::mpsc;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, ScrollDelta, TestAppContext, point, px};

fn open_path(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
) -> (AnyWindowHandle, Entity<RepoView>) {
    let reader = Arc::new(fluxio_git::GixRepository::open(dir).unwrap());
    open_repo(cx, reader, dir, &dir.join("settings"))
}

fn row_of(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) -> usize {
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

fn select(cx: &mut TestAppContext, view: &Entity<RepoView>, row: usize) {
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    cx.run_until_parked();
}

fn open_first_file(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    view: &Entity<RepoView>,
    row: usize,
) {
    select(cx, view, row);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("detail-file", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn lanes_stay_inside_the_graph_column(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "root"]);
    let root = git(d, &["rev-parse", "HEAD"]);
    for i in 0..16 {
        git(d, &["checkout", "-q", "-b", &format!("b{i}"), &root]);
        git(
            d,
            &["commit", "-q", "--allow-empty", "-m", &format!("b{i}")],
        );
    }
    git(d, &["checkout", "-q", "main"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "head"]);
    let (handle, view) = open_path(cx, d);
    let row = cx.update(|cx| {
        let s = view.read(cx).snapshot().unwrap();
        let rows = 0..s.graph.len();
        rows.max_by_key(|row| s.graph.lane(*row)).unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let cell = window.find(("graph-cell", row)).bounds();
        let node = window.find(("graph-node", row)).bounds();
        assert!(
            node.right() <= cell.right() + px(0.5),
            "{node:?} outside {cell:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn refresh_keeps_the_scroll_position(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    for i in 0..80 {
        git(
            d,
            &["commit", "-q", "--allow-empty", "-m", &format!("c{i}")],
        );
    }
    let (handle, view) = open_path(cx, d);
    let (tx, rx) = mpsc::unbounded();
    cx.update(|cx| view.update(cx, |view, cx| view.watch_changes(rx, None, cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.scroll(
            "commit-list",
            ScrollDelta::Pixels(point(px(0.), px(-1500.))),
            cx,
        );
        window.render_frame(cx);
        assert!(window.try_find(("commit-row", 60usize)).is_some());
    })
    .unwrap();
    git(d, &["tag", "unrelated"]);
    tx.unbounded_send(fluxio_git::RepoChange::History).unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("commit-row", 60usize)).is_some());
        assert!(window.try_find(("commit-row", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn hiding_the_refs_panel_widens_the_list_only(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    let (list, detail) = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            (
                window.find("commit-list").bounds().size.width,
                window.find("detail-panel").bounds().size.width,
            )
        })
        .unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-j", cx);
        window.render_frame(cx);
        let detail_after = window.find("detail-panel").bounds().size.width;
        assert!(
            (detail_after - detail).abs() <= px(1.),
            "{detail_after:?} != {detail:?}"
        );
        assert!(window.find("commit-list").bounds().size.width > list);
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_diff_gets_the_space_of_the_refs_panel(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("refs-rail").bounds().size.width <= px(41.));
    })
    .unwrap();
}

#[gpui_kit::test]
fn detail_file_list_is_virtualized(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    for i in 0..300 {
        std::fs::write(d.join(format!("f{i:03}.txt")), "x\n").unwrap();
    }
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "many files"]);
    let (handle, _view) = open_path(cx, d);
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("detail-file", 0usize)).is_some());
        assert!(window.try_find(("detail-file", 299usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn refs_panel_is_virtualized(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "root"]);
    for i in 0..200 {
        git(d, &["branch", &format!("b{i:03}")]);
    }
    let (handle, _view) = open_path(cx, d);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("ref:b000").is_some());
        assert!(window.try_find("ref:b199").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn committer_is_shown_when_it_differs(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let logo = row_of(cx, &view, "Add logo");
    select(cx, &view, logo);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("detail-committer").visible());
    })
    .unwrap();
    let plain = row_of(cx, &view, "Fix date format");
    select(cx, &view, plain);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("detail-committer").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn search_after_a_diff_is_the_one_of_the_list(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    // In the diff, the same keys look in the file.
    for keys in ["escape", "secondary-f"] {
        cx.update_window(handle, |_, window, cx| window.press(keys, cx))
            .unwrap();
        cx.run_until_parked();
    }
    cx.update(|cx| {
        assert_eq!(view.read(cx).diff_path(), None);
        assert!(view.read(cx).search().is_some());
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("search-bar").visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("search-bar").is_none());
        window.press("secondary-j", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(!view.read(cx).refs_panel_visible()));
}

#[gpui_kit::test]
fn a_search_opened_over_a_diff_takes_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-f", cx);
        window.render_frame(cx);
        window.input("format", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(view.read(cx).file_find().is_some());
        assert!(view.read(cx).search().is_none());
    });
}

#[gpui_kit::test]
fn the_branch_filter_opened_over_a_diff_takes_the_keyboard(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-alt-f", cx);
        window.render_frame(cx);
        window.input("export", cx);
        window.render_frame(cx);
        assert!(window.try_find("ref:gh-pages").is_none());
        assert!(window.find("ref:feature/export").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn message_column_keeps_room(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let message = window.find(("commit-message", 2usize)).bounds().size.width;
        assert!(message >= px(100.), "message column is {message:?}");
    })
    .unwrap();
}
