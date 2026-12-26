mod common;

use common::open_demo;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::{CommitId, RepositoryReader};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext};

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

fn id_of(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) -> CommitId {
    let row = row_of(cx, view, summary);
    cx.update(|cx| view.read(cx).snapshot().unwrap().commits[row].id.clone())
}

/// Clicks the menu entry named `label` of the context menu opened on `target`.
fn choose(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    target: gpui_kit::ElementId,
    label: &str,
) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(target, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label(label).bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Selects "Add config" (tagged v0.1), then compares it with "Fix date format".
fn compare_demo(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    AnyWindowHandle,
    Entity<RepoView>,
) {
    let (dir, demo, handle, view) = open_demo(cx);
    let base = row_of(cx, &view, "Add config");
    let target = row_of(cx, &view, "Fix date format");
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(base, cx)));
    cx.run_until_parked();
    choose(
        cx,
        handle,
        ("commit-row", target).into(),
        "Compare with v0.1",
    );
    (dir, demo, handle, view)
}

fn listed_files(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        (0..50usize)
            .map_while(|i| window.try_find(("detail-file", i)))
            .map(|file| file.label().unwrap().to_owned())
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn commit_menu_compares_the_previous_selection_with_the_clicked_commit(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = compare_demo(cx);
    let (base, target) = (
        id_of(cx, &view, "Add config"),
        id_of(cx, &view, "Fix date format"),
    );
    cx.update(|cx| {
        let comparison = view.read(cx).comparison().unwrap();
        assert_eq!(
            (comparison.base.as_ref(), comparison.target.as_ref()),
            (Some(&base), Some(&target))
        );
        assert_eq!(comparison.base_label, "v0.1");
    });
    let expected: Vec<String> = fluxio_git::GixRepository::open(&demo)
        .unwrap()
        .compare(&base, &target)
        .unwrap()
        .into_iter()
        .map(|change| change.path)
        .collect();
    assert!(expected.len() > 1, "{expected:?}");
    assert_eq!(listed_files(cx, handle), expected);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("compare-title").visible());
        assert!(window.try_find("detail-message").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn no_compare_entry_without_another_selected_commit(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(("commit-row", row), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find_by_label("Copy SHA").visible());
        let entries = window.elements();
        assert!(
            !entries.iter().any(|e| e.label().is_some_and(
                |l| l.starts_with("Compare with") && l != "Compare with Uncommitted Changes"
            )),
            "a compare entry is shown"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_compared_file_opens_its_diff_between_the_two_commits(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = compare_demo(cx);
    let (base, target) = (
        id_of(cx, &view, "Add config"),
        id_of(cx, &view, "Fix date format"),
    );
    let files = listed_files(cx, handle);
    let index = files.iter().position(|f| f == "src/app.php").unwrap();
    let hunk = fluxio_git::GixRepository::open(&demo)
        .unwrap()
        .compare_file_diff(&base, &target, "src/app.php")
        .unwrap()
        .hunks[0]
        .clone();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("detail-file", index), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), Some("src/app.php")));
    let header = format!(
        "@@ -{},{} +{},{} @@",
        hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
    );
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("diff-hunk", 0usize)).label(),
            Some(header.as_str())
        );
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).diff_path(), None);
        assert!(view.read(cx).comparison().is_some());
    });
}

#[gpui_kit::test]
fn swap_reverses_and_escape_closes_the_comparison(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = compare_demo(cx);
    let base = id_of(cx, &view, "Add config");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("compare-swap", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).comparison().unwrap().target.as_ref(),
            Some(&base)
        )
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).comparison().is_none()));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("detail-message").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn selecting_another_commit_ends_the_comparison(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, view) = compare_demo(cx);
    let other = row_of(cx, &view, "Initial commit");
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(other, cx)));
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).comparison().is_none()));
}

#[gpui_kit::test]
fn branch_menu_compares_the_current_branch_with_the_branch(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    choose(
        cx,
        handle,
        "ref:gh-pages".into(),
        "Compare with Current Branch",
    );
    cx.update(|cx| {
        let view = view.read(cx);
        let snapshot = view.snapshot().unwrap();
        let head = snapshot.head.target().unwrap().clone();
        let branch = snapshot
            .refs
            .iter()
            .find(|r| r.name == "gh-pages")
            .unwrap()
            .target
            .clone();
        let comparison = view.comparison().unwrap();
        assert_eq!(
            (comparison.base.as_ref(), comparison.target.as_ref()),
            (Some(&head), Some(&branch))
        );
        assert_eq!(comparison.base_label, "main");
        assert_eq!(comparison.target_label, "gh-pages");
    });
}

#[gpui_kit::test]
fn a_branch_is_compared_with_the_disk_and_follows_it(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    let menu = "Compare with Uncommitted Changes";
    choose(cx, handle, "ref:main".into(), menu);
    cx.update(|cx| {
        let comparison = view.read(cx).comparison().unwrap();
        assert!(comparison.base.is_some() && comparison.target.is_none());
        assert_eq!(comparison.base_label, "main");
        assert_eq!(comparison.target_label, "Uncommitted changes");
    });
    let before = listed_files(cx, handle);

    std::fs::write(demo.join("zz-added.txt"), "one\n").unwrap();
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    let mut expected = before.clone();
    expected.push("zz-added.txt".to_owned());
    assert_eq!(listed_files(cx, handle), expected);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("compare-follows").visible());
        window.click(("detail-file", before.len()), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let lines = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let diff = &view.read(cx).diff_document()?.diff;
            Some(diff.hunks[0].lines.len())
        })
    };
    assert_eq!(lines(cx), Some(1));
    std::fs::write(demo.join("zz-added.txt"), "one\ntwo\n").unwrap();
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert_eq!(lines(cx), Some(2));

    // The other way round, the file is one that goes away.
    cx.update(|cx| view.update(cx, |view, cx| view.swap_comparison(cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.comparison().unwrap().base.is_none());
        let last = view.listed_changes().unwrap().last().unwrap();
        assert_eq!(last.status, fluxio_core::ChangeStatus::Deleted);
    });
}
