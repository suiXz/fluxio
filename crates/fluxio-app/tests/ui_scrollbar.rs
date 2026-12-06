mod common;

use std::sync::Arc;

use common::{git, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::component::Theme;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext, point, px,
};

/// 60 commits and branches; the last commit adds 60 files, one of them with 200 lines.
fn open_long_repo(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<RepoView>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    for i in 0..60 {
        std::fs::write(path.join("a.txt"), format!("{i}\n")).unwrap();
        if i == 59 {
            let lines: String = (0..200).map(|l| format!("line {l}\n")).collect();
            std::fs::write(path.join("a.txt"), lines).unwrap();
            for f in 0..60 {
                std::fs::write(path.join(format!("b{f:02}.txt")), "b\n").unwrap();
            }
        }
        git(path, &["add", "-A"]);
        git(path, &["commit", "-q", "-m", &format!("c{i}")]);
        git(path, &["branch", &format!("b{i:02}")]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(path).unwrap());
    let (handle, view) = open_repo(cx, reader, path, &path.join("settings"));
    cx.update(|cx| Theme::set_scrollbar_mode(ScrollbarMode::Always, cx));
    (dir, handle, view)
}

/// Drags the scrollbar of `area` from its top to its bottom and checks that `last` comes into view.
fn drag_to_the_end(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    area: &'static str,
    last: impl Into<ElementId>,
) {
    let last = last.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find(last.clone()).is_none(), "{area}: too short");
        let bounds = window.find(area).bounds();
        let x = bounds.right() - px(7.);
        let (top, bottom) = (bounds.top() + px(10.), bounds.bottom() - px(2.));
        window.pointer_move(point(x, top), None, cx);
        window.pointer_down(point(x, top), MouseButton::Left, cx);
        window.render_frame(cx);
        for y in [top + px(20.), bottom] {
            window.pointer_move(point(x, y), Some(MouseButton::Left), cx);
            window.render_frame(cx);
        }
        window.pointer_up(point(x, bottom), MouseButton::Left, cx);
        window.render_frame(cx);
        assert!(window.try_find(last).is_some(), "{area}: did not scroll");
    })
    .unwrap();
}

#[gpui_kit::test]
fn commits_branches_and_files_have_a_scrollbar(cx: &mut TestAppContext) {
    let (_dir, handle, _view) = open_long_repo(cx);
    drag_to_the_end(cx, handle, "commit-scroll", ("commit-row", 59usize));
    drag_to_the_end(cx, handle, "refs-scroll", "ref:b59");
    drag_to_the_end(cx, handle, "files-scroll", ("detail-file", 60usize));
}

#[gpui_kit::test]
fn the_diff_and_the_file_history_have_a_scrollbar(cx: &mut TestAppContext) {
    let (_dir, handle, view) = open_long_repo(cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.set_diff_layout(fluxio_app::settings::DiffLayout::Split, cx);
            view.open_diff("a.txt".into(), window, cx);
            view.open_history("a.txt", cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    drag_to_the_end(cx, handle, "diff-scroll", ("diff-new", 200usize));
    drag_to_the_end(cx, handle, "history-scroll", ("history-commit", 59usize));
}
