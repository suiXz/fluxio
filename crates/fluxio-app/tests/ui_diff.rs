mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};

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

/// Selects a commit, then clicks its first changed file.
fn open_first_file(
    cx: &mut TestAppContext,
    handle: gpui_kit::AnyWindowHandle,
    view: &Entity<RepoView>,
    row: usize,
) {
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("detail-file", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Repository whose last commit turns `before` into `after` in `file.txt`.
fn repo_with_change(
    cx: &mut TestAppContext,
    before: &[u8],
    after: &[u8],
) -> (
    tempfile::TempDir,
    gpui_kit::AnyWindowHandle,
    Entity<RepoView>,
) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (content, message) in [(before, "before"), (after, "after")] {
        std::fs::write(dir.path().join("file.txt"), content).unwrap();
        git(dir.path(), &["add", "file.txt"]);
        git(dir.path(), &["commit", "-q", "-m", message]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    open_first_file(cx, handle, &view, 0);
    (dir, handle, view)
}

#[gpui_kit::test]
fn opening_a_file_shows_its_hunk(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), Some("src/app.php")));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("diff-hunk", 0usize)).label(),
            Some("@@ -2,7 +2,7 @@")
        );
        assert!(window.try_find("commit-list").is_none());
        assert!(window.find("refs-rail").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_closes_the_diff(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), None));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("commit-list").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn binary_file_shows_a_notice(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Add logo");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("diff-binary").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn missing_final_newline_is_marked(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = repo_with_change(cx, b"a\nb\nc", b"a\nb\nc\n");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!((0..10usize).any(|i| window.try_find(("eol-missing", i)).is_some()));
    })
    .unwrap();
}

#[gpui_kit::test]
fn huge_diff_is_truncated(cx: &mut TestAppContext) {
    let big: String = (0..30_000).map(|i| format!("line {i}\n")).collect();
    let (_dir, handle, _view) = repo_with_change(cx, b"", big.as_bytes());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("diff-truncated").visible());
    })
    .unwrap();
}
