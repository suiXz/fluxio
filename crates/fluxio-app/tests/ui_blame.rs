mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::settings::Appearance;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::theme::apply_appearance;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

fn select(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) {
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            let commits = &view.snapshot().unwrap().commits;
            let row = commits.iter().position(|c| c.summary == summary).unwrap();
            view.select_row(row, cx);
        })
    });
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

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<ElementId>) {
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

/// Label of an element, when it is shown.
fn label(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Option<String> {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .map(|element| element.label().unwrap_or_default().to_owned())
    })
    .unwrap()
}

/// Opens the blame of src/app.php as of "Fix date format", from its diff.
fn blame_app(cx: &mut TestAppContext, handle: AnyWindowHandle, view: &Entity<RepoView>) {
    select(cx, view, "Fix date format");
    click(cx, handle, ("detail-file", 0usize));
    click(cx, handle, "diff-blame");
}

#[gpui_kit::test]
fn the_diff_header_opens_the_blame_of_the_whole_file(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    blame_app(cx, handle, &view);
    let text = |cx: &mut TestAppContext, row: usize| label(cx, handle, ("blame-line", row));
    assert_eq!(text(cx, 0).as_deref(), Some("<?php"));
    assert_eq!(text(cx, 4).as_deref(), Some("$format = 'Y-m-d';"));
    assert_eq!(text(cx, 9).as_deref(), Some("echo date($format);"));
    assert_eq!(text(cx, 10), None);
    let origin = |cx: &mut TestAppContext, row: usize| label(cx, handle, ("blame-origin", row));
    assert_eq!(origin(cx, 0).as_deref(), Some("Initial commit"));
    assert_eq!(origin(cx, 3).as_deref(), Some("Initial commit"));
    assert_eq!(origin(cx, 4).as_deref(), Some("Fix date format"));
    assert_eq!(origin(cx, 5).as_deref(), Some("Initial commit"));
}

#[gpui_kit::test]
fn escape_goes_back_to_the_diff(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    blame_app(cx, handle, &view);
    cx.update(|cx| assert_eq!(view.read(cx).blame_path(), Some("src/app.php")));
    press_escape(cx, handle);
    cx.update(|cx| {
        assert_eq!(view.read(cx).blame_path(), None);
        assert_eq!(view.read(cx).diff_path(), Some("src/app.php"));
    });
    assert!(label(cx, handle, ("diff-hunk", 0usize)).is_some());
}

#[gpui_kit::test]
fn the_file_menu_opens_the_blame(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(("detail-file", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label("Blame").bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(label(cx, handle, ("blame-line", 0usize)).is_some());
    press_escape(cx, handle);
    cx.update(|cx| assert_eq!(view.read(cx).blame_path(), None));
    assert!(label(cx, handle, "commit-list").is_some());
}

#[gpui_kit::test]
fn a_click_on_the_margin_selects_the_commit_and_keeps_the_blame(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    blame_app(cx, handle, &view);
    click(cx, handle, ("blame-origin", 7usize));
    assert_eq!(selected_summary(cx, &view), "Initial commit");
    assert_eq!(
        label(cx, handle, "detail-message").as_deref(),
        Some("Initial commit")
    );
    cx.update(|cx| assert_eq!(view.read(cx).blame_path(), Some("src/app.php")));
    assert_eq!(
        label(cx, handle, ("blame-line", 4usize)).as_deref(),
        Some("$format = 'Y-m-d';"),
        "the file is still the one of the first commit"
    );
    press_escape(cx, handle);
    assert!(label(cx, handle, "commit-list").is_some());
    assert_eq!(selected_summary(cx, &view), "Initial commit");
}

#[gpui_kit::test]
fn opening_a_file_replaces_the_blame_with_its_diff(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    blame_app(cx, handle, &view);
    click(cx, handle, ("blame-origin", 0usize));
    click(cx, handle, ("detail-file", 0usize));
    cx.update(|cx| {
        assert_eq!(view.read(cx).blame_path(), None);
        assert_eq!(view.read(cx).diff_path(), Some("README.md"));
    });
}

#[gpui_kit::test]
fn a_commit_of_the_history_is_blamed_under_the_name_the_file_had(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Rename config");
    click(cx, handle, ("detail-file", 0usize));
    click(cx, handle, "diff-history");
    click(cx, handle, ("history-commit", 1usize));
    click(cx, handle, "diff-blame");
    cx.update(|cx| assert_eq!(view.read(cx).blame_path(), Some("config/app.yaml")));
    assert_eq!(
        label(cx, handle, ("blame-origin", 0usize)).as_deref(),
        Some("Add config")
    );
    assert!(label(cx, handle, "history-path").is_some());
}

#[gpui_kit::test]
fn the_blame_opens_on_the_hunk_being_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join(".gitignore"), "settings\n").unwrap();
    for changed in ["before", "after"] {
        let lines: String = (0..400)
            .map(|i| match i {
                10 | 300 => format!("{changed} {i}\n"),
                _ => format!("line {i}\n"),
            })
            .collect();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.path().join(name), &lines).unwrap();
        }
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", changed]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    click(cx, handle, ("detail-file", 0usize));
    cx.update(|cx| view.update(cx, |view, cx| view.step_hunk(1, cx)));
    click(cx, handle, "diff-blame");
    assert_eq!(
        label(cx, handle, ("blame-line", 300usize)).as_deref(),
        Some("after 300")
    );
    assert_eq!(label(cx, handle, ("blame-line", 0usize)), None);

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.open_blame("b.txt", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        label(cx, handle, ("blame-line", 0usize)).is_some(),
        "the hunk of another file does not count"
    );
}

#[gpui_kit::test]
fn binary_and_unreadable_files_show_a_message(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Add logo");
    click(cx, handle, ("detail-file", 0usize));
    click(cx, handle, "diff-blame");
    assert_eq!(
        label(cx, handle, "blame-message").as_deref(),
        Some("Binary file: no blame shown.")
    );
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.open_blame("nope.txt", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    let message = label(cx, handle, "blame-message").unwrap();
    assert!(message.starts_with("Cannot read the blame: "), "{message}");
}

#[gpui_kit::test]
fn the_blame_follows_the_theme(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    blame_app(cx, handle, &view);
    cx.update(|cx| assert_eq!(view.read(cx).blame_is_dark(), Some(true)));
    cx.update(|cx| apply_appearance(Appearance::Light, cx));
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).blame_is_dark(), Some(false)));
}

#[gpui_kit::test]
fn an_older_commit_of_the_history_is_blamed_as_it_was(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, "Fix date format");
    click(cx, handle, ("detail-file", 0usize));
    click(cx, handle, "diff-history");
    click(cx, handle, ("history-commit", 1usize));
    click(cx, handle, "diff-blame");
    assert_eq!(
        label(cx, handle, ("blame-line", 4usize)).as_deref(),
        Some("$format = 'd/m/Y';")
    );
}
