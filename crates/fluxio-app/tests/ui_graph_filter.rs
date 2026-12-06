mod common;

use common::open_demo;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext};

fn shown(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) -> bool {
    cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .any(|c| c.summary == summary)
    })
}

/// Right-clicks a ref of the side panel, then clicks the menu entry named `label`.
fn choose(cx: &mut TestAppContext, handle: AnyWindowHandle, git_ref: &str, label: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(format!("ref:{git_ref}"), cx);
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

#[gpui_kit::test]
fn hiding_a_branch_filters_the_graph_until_show_all(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    choose(cx, handle, "gh-pages", "Hide");
    assert!(!shown(cx, &view, "Publish docs"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("graph-filter").label(), Some("1 ref hidden"));
        assert!(window.find("ref:gh-pages").visible());
        window.click("show-all-refs", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shown(cx, &view, "Publish docs"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("graph-filter").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn show_only_keeps_one_branch_and_show_brings_one_back(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    choose(cx, handle, "main", "Show Only This");
    assert!(shown(cx, &view, "Initial commit"));
    assert!(!shown(cx, &view, "Publish docs"));
    choose(cx, handle, "gh-pages", "Show");
    assert!(shown(cx, &view, "Publish docs"));
    assert!(!shown(cx, &view, "Report polish"));
}
