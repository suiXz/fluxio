mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::RepoView;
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

fn select(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) {
    let row = row_of(cx, view, summary);
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    cx.run_until_parked();
}

fn selected_summary(cx: &mut TestAppContext, view: &Entity<RepoView>) -> String {
    cx.update(|cx| {
        let view = view.read(cx);
        view.snapshot().unwrap().commits[view.selected_row().unwrap()]
            .summary
            .clone()
    })
}

/// Right clicks the first changed file and clicks the menu entry named `label`.
fn choose_on_file(cx: &mut TestAppContext, handle: AnyWindowHandle, label: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(("detail-file", 0usize), cx);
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

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn press_escape(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Commits listed in the history panel, as shown.
fn listed(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        (0..50usize)
            .map_while(|i| window.try_find(("history-commit", i)))
            .map(|row| row.label().unwrap().to_owned())
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_file_menu_lists_the_commits_that_changed_the_file(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    choose_on_file(cx, handle, "File History");
    assert_eq!(listed(cx, handle), ["Fix date format", "Initial commit"]);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("history-path").label(), Some("src/app.php"));
        assert_eq!(window.find("history-summary").label(), Some("2 commits"));
        assert!(window.try_find("detail-message").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_file_menu_copies_the_path(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    choose_on_file(cx, handle, "Copy Path");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("src/app.php"));
}

#[gpui_kit::test]
fn a_listed_commit_opens_its_diff_under_the_name_the_file_had(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Rename config");
    choose_on_file(cx, handle, "File History");
    assert_eq!(listed(cx, handle), ["Rename config", "Add config"]);
    click(cx, handle, ("history-commit", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), Some("config/app.yaml")));
    assert_eq!(selected_summary(cx, &view), "Add config");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let header = window.find(("diff-hunk", 0usize));
        assert_eq!(header.label(), Some("@@ -0,0 +1,1 @@"));
        assert!(window.try_find("diff-history").is_none());
    })
    .unwrap();
    assert_eq!(listed(cx, handle).len(), 2, "the list stays open");
}

#[gpui_kit::test]
fn escape_closes_the_diff_then_the_history(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    choose_on_file(cx, handle, "File History");
    click(cx, handle, ("history-commit", 1usize));
    press_escape(cx, handle);
    cx.update(|cx| {
        assert_eq!(view.read(cx).diff_path(), None);
        assert!(view.read(cx).file_history().is_some());
    });
    press_escape(cx, handle);
    cx.update(|cx| assert!(view.read(cx).file_history().is_none()));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let message = window.find("detail-message");
        assert_eq!(message.label(), Some("Initial commit"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_diff_header_opens_the_history_and_keeps_the_diff(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    click(cx, handle, ("detail-file", 0usize));
    click(cx, handle, "diff-history");
    assert_eq!(listed(cx, handle), ["Fix date format", "Initial commit"]);
    cx.update(|cx| assert_eq!(view.read(cx).diff_path(), Some("src/app.php")));
    click(cx, handle, "history-close");
    cx.update(|cx| {
        assert!(view.read(cx).file_history().is_none());
        assert_eq!(view.read(cx).diff_path(), Some("src/app.php"));
    });
}

#[gpui_kit::test]
fn selecting_another_commit_ends_the_history(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    choose_on_file(cx, handle, "File History");
    select(cx, &view, "Add config");
    cx.update(|cx| assert!(view.read(cx).file_history().is_none()));
}

#[gpui_kit::test]
fn a_file_of_a_comparison_opens_its_history(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    // From feature/report to main: report.php is deleted, and only known on the base side.
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.compare_with_head("refs/heads/feature/report", cx);
            view.swap_comparison(cx);
        })
    });
    cx.run_until_parked();
    let index = cx.update(|cx| {
        let changes = view.read(cx).listed_changes().unwrap();
        changes.iter().position(|c| c.path == "src/report.php")
    });
    click(cx, handle, ("detail-file", index.unwrap()));
    click(cx, handle, "diff-history");
    assert_eq!(
        listed(cx, handle),
        [
            "Report polish",
            "Report export button",
            "Report filters",
            "Report totals",
            "Report skeleton"
        ]
    );
    cx.update(|cx| {
        assert!(view.read(cx).comparison().is_none());
        assert_eq!(view.read(cx).diff_path(), None);
    });
}

#[gpui_kit::test]
fn a_new_commit_is_added_to_the_open_history(cx: &mut TestAppContext) {
    let (_dir, demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    choose_on_file(cx, handle, "File History");
    std::fs::write(demo.join("src/app.php"), "<?php\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Empty the app"]);
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert_eq!(
        listed(cx, handle),
        ["Empty the app", "Fix date format", "Initial commit"]
    );
}

#[gpui_kit::test]
fn closing_the_diff_shows_the_chosen_commit_in_a_long_graph(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for i in 0..100 {
        if i % 99 == 0 {
            std::fs::write(dir.path().join("a.txt"), format!("{i}\n")).unwrap();
            git(dir.path(), &["add", "a.txt"]);
        }
        let message = format!("c{i}");
        git(
            dir.path(),
            &["commit", "-q", "--allow-empty", "-m", &message],
        );
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    choose_on_file(cx, handle, "File History");
    assert_eq!(listed(cx, handle), ["c99", "c0"]);
    click(cx, handle, ("history-commit", 1usize));
    press_escape(cx, handle);
    assert_eq!(selected_summary(cx, &view), "c0");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find(("commit-row", 99usize)).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_stash_is_listed_under_its_own_message(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "On main: WIP notes");
    choose_on_file(cx, handle, "File History");
    assert_eq!(listed(cx, handle), ["WIP notes", "Local work not pushed"]);
}
