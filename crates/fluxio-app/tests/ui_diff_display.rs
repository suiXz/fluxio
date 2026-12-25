mod common;

use std::sync::Arc;

use common::{choose_in_menu, git, open_repo};
use fluxio_app::settings::{DiffLayout, Settings};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, point, px};

/// A file of 60 lines changed on the 10th, now very long, and from the 30th to the 45th, not staged.
fn open_changed_file(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<RepoView>) {
    let dir = tempfile::tempdir().unwrap();
    let text = |changed: bool| -> String {
        let line = |i: usize| match i {
            10 if changed => format!("changed {}\n", "several words ".repeat(40)),
            30..=45 if changed => format!("changed {i}\n"),
            _ => format!("line {i}\n"),
        };
        (1..=60).map(line).collect()
    };
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("file.txt"), text(false)).unwrap();
    git(dir.path(), &["add", "file.txt"]);
    git(dir.path(), &["commit", "-q", "-m", "First"]);
    std::fs::write(dir.path().join("file.txt"), text(true)).unwrap();
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let settings = dir.path().join(".git/settings");
    let (handle, view) = open_repo(cx, reader, dir.path(), &settings);
    common::resize(cx, handle, 1200., 2000.);
    click(cx, handle, "working-row");
    click(cx, handle, ("unstaged-file", 0usize));
    (dir, handle, view)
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

/// Labels of the lines drawn, from the top.
fn lines(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let rows = (0..90usize).filter_map(|row| window.try_find(("diff-line", row)));
        rows.filter_map(|row| row.label().map(str::to_owned))
            .collect()
    })
    .unwrap()
}

fn height(cx: &mut TestAppContext, handle: AnyWindowHandle, id: (&'static str, usize)) -> f32 {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.find(id).bounds().size.height.into()
    })
    .unwrap()
}

#[gpui_kit::test]
fn hidden_lines_show_one_gap_at_a_time(cx: &mut TestAppContext) {
    let (dir, handle, view) = open_changed_file(cx);
    cx.update(common::with_git);
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    assert_eq!(lines(cx, handle)[0], "line 7");
    for (gap, label) in [(0usize, "6 lines"), (1, "13 lines"), (2, "12 lines")] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(("diff-unfold", gap)).label(), Some(label));
        })
        .unwrap();
    }
    click(cx, handle, ("diff-unfold", 0usize));
    let shown = lines(cx, handle);
    assert_eq!(shown[0], "line 1");
    assert!(!shown.contains(&"line 20".to_owned()));
    // Staging a hunk is not disturbed by the lines above it.
    cx.update(|cx| view.update(cx, |view, cx| view.take_hunk(0, cx)));
    cx.run_until_parked();
    let staged = git(dir.path(), &["diff", "--cached", "--stat"]);
    assert!(staged.contains("1 insertion"), "{staged}");
}

#[gpui_kit::test]
fn the_whole_file_is_shown_and_remembered(cx: &mut TestAppContext) {
    let (dir, handle, view) = open_changed_file(cx);
    choose_in_menu(cx, handle, "diff-display", "Whole File");
    let shown = lines(cx, handle);
    // The 60 lines, and the old version of the changed ones.
    assert_eq!(shown.len(), 77);
    assert_eq!(
        (shown[0].as_str(), shown[76].as_str()),
        ("line 1", "line 60")
    );
    let settings = dir.path().join(".git/settings");
    assert!(Settings::load(&settings).diff_whole_file);
    cx.update(|cx| view.update(cx, |view, cx| view.set_diff_layout(DiffLayout::Split, cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("diff-new", 0usize)).label(), Some("line 1"));
    })
    .unwrap();
    cx.update(|cx| view.update(cx, |view, cx| view.set_whole_file(false, cx)));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("diff-new", 1usize)).label(), Some("line 7"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn long_lines_go_on_below(cx: &mut TestAppContext) {
    let (dir, handle, view) = open_changed_file(cx);
    // Header, three lines, the old line, then the long one.
    assert_eq!(height(cx, handle, ("diff-line", 5)), 20.);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("alt-z", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let tall = height(cx, handle, ("diff-line", 5));
    assert!(tall >= 40. && tall % 20. == 0., "{tall}");
    assert_eq!(height(cx, handle, ("diff-line", 6)), 20.);
    assert!(Settings::load(&dir.path().join(".git/settings")).diff_wrap);

    // The rows after it are found where they are.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let row = window.find(("diff-line", 6usize)).bounds();
        let long = window.find(("diff-line", 5usize)).bounds();
        assert_eq!(row.top(), long.bottom());
        let word = point(row.left() + px(110.), row.center().y);
        window.drag(word, word + point(px(60.), px(0.)), cx);
    })
    .unwrap();
    let selected = cx.update(|cx| view.read(cx).selected_code());
    let selected = selected.expect("some text of the row");
    assert!("line 11".contains(&selected), "{selected}");

    // Both sides of a pair keep the same height.
    cx.update(|cx| view.update(cx, |view, cx| view.set_diff_layout(DiffLayout::Split, cx)));
    let new = height(cx, handle, ("diff-new", 4));
    assert!(
        new > tall,
        "{new} in half of the width, {tall} in all of it"
    );
    assert_eq!(height(cx, handle, ("diff-old", 4)), new);
}

#[gpui_kit::test]
fn the_same_lines_stay_in_sight_when_the_view_changes(cx: &mut TestAppContext) {
    let (_dir, handle, view) = open_changed_file(cx);
    common::resize(cx, handle, 1200., 420.);
    let top_of_change = |cx: &mut TestAppContext| -> f32 {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let row = (0..90usize)
                .filter_map(|row| window.try_find(("diff-line", row)))
                .find(|row| row.label() == Some("line 30"));
            row.expect("the change in sight").bounds().top().into()
        })
        .unwrap()
    };
    cx.update(|cx| view.update(cx, |view, cx| view.step_hunk(1, cx)));
    let before = top_of_change(cx);
    for change in [
        RepoView::set_whole_file as fn(&mut RepoView, bool, &mut gpui_kit::Context<RepoView>),
        RepoView::set_diff_wrap,
    ] {
        for on in [true, false] {
            cx.update(|cx| view.update(cx, |view, cx| change(view, on, cx)));
            cx.run_until_parked();
            assert_eq!(top_of_change(cx), before);
        }
    }
}
