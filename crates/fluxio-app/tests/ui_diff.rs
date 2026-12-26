mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::settings::{DiffLayout, Settings};
use fluxio_app::ui::diff_view::{DiffDocument, SplitItem};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, px};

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
fn a_file_kept_by_git_lfs_shows_its_sizes(cx: &mut TestAppContext) {
    let pointer = |size: u64| {
        let start = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a";
        format!("{start}\nsize {size}\n").into_bytes()
    };
    let (_dir, handle, _view) = repo_with_change(cx, &pointer(3 << 20), &pointer(5 << 20));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("diff-lfs-mark").visible());
        assert_eq!(window.find("diff-lfs").label(), Some("3.0 MiB → 5.0 MiB"));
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

fn change_hunk() -> fluxio_core::FileDiff {
    use fluxio_core::{DiffLine, FileDiff, Hunk, LineEnding, LineKind};
    let line = |kind, old_line, new_line, content: &str| DiffLine {
        kind,
        old_line,
        new_line,
        content: content.to_owned(),
        ending: LineEnding::Lf,
    };
    FileDiff {
        path: "app.php".into(),
        old_path: None,
        is_binary: false,
        lfs: None,
        hunks: vec![Hunk {
            old_start: 1,
            old_lines: 2,
            new_start: 1,
            new_lines: 1,
            lines: vec![
                line(LineKind::Removed, Some(1), None, "$format = 'd/m/Y';"),
                line(LineKind::Removed, Some(2), None, "// gone"),
                line(LineKind::Added, None, Some(1), "$format = 'Y-m-d';"),
            ],
        }],
        gaps: Vec::new(),
    }
}

#[test]
fn document_marks_the_changed_words_of_facing_lines() {
    let doc = DiffDocument::new(change_hunk(), true);
    assert_eq!(doc.words[0][0], vec![11..16]);
    assert!(doc.words[0][1].is_empty());
    assert_eq!(doc.words[0][2], vec![11..16]);
}

#[test]
fn document_has_side_by_side_rows() {
    let doc = DiffDocument::new(change_hunk(), true);
    assert_eq!(
        doc.split_items,
        vec![
            SplitItem::Header(0),
            SplitItem::Pair(0, Some(0), Some(2)),
            SplitItem::Pair(0, Some(1), None),
        ]
    );
    assert_eq!(doc.split_hunk_rows, vec![0]);
}

#[gpui_kit::test]
fn side_by_side_layout_is_chosen_and_remembered(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("diff-old", 4usize)).is_none());
        window.click("diff-layout-split", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let old = window.find(("diff-old", 4usize));
        let new = window.find(("diff-new", 4usize));
        assert_eq!(old.label(), Some("$format = 'd/m/Y';"));
        assert_eq!(new.label(), Some("$format = 'Y-m-d';"));
        assert!(old.bounds().right() <= new.bounds().left());
        assert_eq!(old.bounds().top(), new.bounds().top());
    })
    .unwrap();
    let settings = dir.path().join("settings");
    assert_eq!(Settings::load(&settings).diff_layout, DiffLayout::Split);

    let reader = Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &settings);
    open_first_file(cx, handle, &view, row);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(("diff-new", 4usize)).visible());
        window.click("diff-layout-unified", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("diff-new", 4usize)).is_none());
        assert!(window.find(("diff-hunk", 0usize)).visible());
    })
    .unwrap();
    assert_eq!(Settings::load(&settings).diff_layout, DiffLayout::Unified);
}

#[gpui_kit::test]
fn hunk_navigation_works_side_by_side(cx: &mut TestAppContext) {
    let before: String = (0..400).map(|i| format!("line {i}\n")).collect();
    let after: String = (0..400)
        .map(|i| match i % 10 {
            5 => format!("line {i} changed\n"),
            _ => format!("line {i}\n"),
        })
        .collect();
    let (_dir, handle, view) = repo_with_change(cx, before.as_bytes(), after.as_bytes());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("diff-layout-split", cx);
    })
    .unwrap();
    cx.run_until_parked();
    for _ in 0..5 {
        cx.update(|cx| view.update(cx, |view, cx| view.step_hunk(1, cx)));
    }
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let list_top = window.find("diff-view").bounds().top() + px(48.);
        let header = window.find(("diff-hunk", 5usize)).bounds().top();
        assert!(
            (header - list_top).abs() <= px(0.5),
            "{header:?} != {list_top:?}"
        );
        assert!(window.try_find(("diff-hunk", 0usize)).is_none());
    })
    .unwrap();
}
