mod common;

use common::open_demo;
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

/// Right-clicks a commit row, then clicks the menu entry named `label`.
fn choose(cx: &mut TestAppContext, handle: AnyWindowHandle, row: usize, label: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(("commit-row", row), cx);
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

fn clipboard(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[gpui_kit::test]
fn right_click_selects_the_commit_and_copies_its_sha(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Fix date format");
    choose(cx, handle, row, "Copy SHA");
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(row)));
    let sha = cx.update(|cx| {
        view.read(cx).snapshot().unwrap().commits[row]
            .id
            .to_string()
    });
    assert_eq!(clipboard(cx), Some(sha));
}

#[gpui_kit::test]
fn menu_copies_short_sha_summary_and_branch_name(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let row = row_of(cx, &view, "Topic c");
    let short = cx.update(|cx| {
        view.read(cx).snapshot().unwrap().commits[row]
            .id
            .short()
            .to_owned()
    });
    choose(cx, handle, row, "Copy Short SHA");
    assert_eq!(clipboard(cx), Some(short));
    choose(cx, handle, row, "Copy Summary");
    assert_eq!(clipboard(cx), Some("Topic c".to_owned()));
    choose(cx, handle, row, "Copy “topic/c”");
    assert_eq!(clipboard(cx), Some("topic/c".to_owned()));
}
