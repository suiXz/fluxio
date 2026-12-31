mod common;

use std::sync::Arc;

use common::{git, make_demo, open_demo, open_repo};
use fluxio_app::model::graph_column::GraphColumn;
use fluxio_app::model::skin::LAGON;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext, px};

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

#[gpui_kit::test]
fn ref_column_shows_first_label_and_count(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let merge = row_of(cx, &view, "Merge topics a, b and c");
    let unlabelled = row_of(cx, &view, "Fix date format");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("ref-label", 2usize)).label(), Some("main"));
        assert_eq!(window.find(("ref-label", merge)).label(), Some("main"));
        assert!(window.try_find(("ref-label", unlabelled)).is_none());
    })
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["tag", "t1"]);
    git(&demo, &["tag", "t2"]);
    let reader = Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    let (handle, _view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("ref-label", 2usize)).label(), Some("main +2"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_label_says_where_its_branch_is_and_which_one_is_current(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let expected = [
        (
            "Local work not pushed",
            vec!["label-current", "label-local"],
        ),
        ("Merge topics a, b and c", vec!["label-remote"]),
        ("Publish docs", vec!["label-local"]),
        ("Rename config", vec!["label-tag"]),
    ];
    for (summary, icons) in expected {
        let row = row_of(cx, &view, summary);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let shown = ["label-current", "label-local", "label-remote", "label-tag"]
                .into_iter()
                .filter(|id| window.try_find((*id, row)).is_some())
                .collect::<Vec<_>>();
            assert_eq!(shown, icons, "{summary}");
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn node_style_follows_the_commit_kind(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let merge = row_of(cx, &view, "Merge topics a, b and c");
    let logo = row_of(cx, &view, "Add logo");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("graph-node", merge)).label(), Some("merge"));
        assert_eq!(window.find(("graph-node", 0usize)).label(), Some("stash"));
        assert_eq!(window.find(("graph-node", logo)).label(), Some("BP"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn stash_has_no_ref_label(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("ref-label", 0usize)).is_none());
        assert!(window.try_find(("ref-label", 1usize)).is_none());
        assert!(window.find(("stash-icon", 0usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn nodes_have_fixed_sizes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let logo = row_of(cx, &view, "Add logo");
    let merge = row_of(cx, &view, "Merge topics a, b and c");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let size = |row: usize| window.find(("graph-node", row)).bounds().size.width;
        assert_eq!(size(logo), gpui_kit::px(22.));
        assert_eq!(size(merge), gpui_kit::px(10.));
        assert_eq!(size(0), gpui_kit::px(18.));
    })
    .unwrap();
}

#[gpui_kit::test]
fn nodes_are_centered_on_their_line_however_many_lanes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("wide");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "root"]);
    for i in 0..20 {
        let branch = format!("b{i}");
        git(&repo, &["switch", "-q", "-c", &branch, "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", &branch]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    let lanes: Vec<usize> = cx.update(|cx| {
        let view = view.read(cx);
        let graph = &view.snapshot().unwrap().graph;
        (0..graph.len()).map(|row| graph.lane(row)).collect()
    });
    let count = lanes.iter().max().unwrap() + 1;
    assert!(count >= 20, "{count} lanes");
    let width = cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.find(("graph-cell", 0usize)).bounds().size.width / px(1.)
    });
    let column = GraphColumn::fit(count, &LAGON, Some(width.unwrap()), f32::INFINITY);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        for (row, lane) in lanes.into_iter().enumerate() {
            let cell = window.find(("graph-cell", row)).bounds();
            let node = window.find(("graph-node", row)).bounds();
            let line = cell.left() + px(column.node_x(lane));
            assert!(
                (node.center().x - line).abs() <= px(0.6),
                "lane {lane}: node at {:?}, line at {line:?}",
                node.center().x
            );
            assert!(
                node.left() >= cell.left() - px(0.6) && node.right() <= cell.right() + px(0.6),
                "lane {lane}: {node:?} is cut by {cell:?}"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_long_name_leaves_the_count_of_the_others(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let long = "feature/a-very-long-name-that-no-column-has-the-room-to-show";
    git(&demo, &["branch", long, "feature/report"]);
    let reader = Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    let row = row_of(cx, &view, "Report polish");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let label = window.find(("ref-label", row)).bounds();
        let others = window.find(("label-others", row)).bounds();
        assert!(others.right() < label.right(), "{others:?} in {label:?}");
    })
    .unwrap();
}
