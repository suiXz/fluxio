mod common;

use std::path::Path;
use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::settings::Settings;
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

/// Opens the repository again, with the settings of the first window.
fn reopen(cx: &mut TestAppContext, dir: &Path, repo: &Path) -> (AnyWindowHandle, Entity<RepoView>) {
    let reader = Arc::new(fluxio_git::GixRepository::open(repo).unwrap());
    open_repo(cx, reader, repo, &dir.join("settings"))
}

fn hidden_count(cx: &mut TestAppContext, view: &Entity<RepoView>) -> usize {
    cx.update(|cx| view.read(cx).snapshot().unwrap().hidden_count())
}

#[gpui_kit::test]
fn the_filter_comes_back_but_new_branches_are_shown(cx: &mut TestAppContext) {
    let (dir, demo, handle, _view) = open_demo(cx);
    choose(cx, handle, "main", "Show Only This");
    git(&demo, &["switch", "-q", "--orphan", "fresh"]);
    git(
        &demo,
        &["commit", "-q", "--allow-empty", "-m", "Fresh work"],
    );

    let (handle, view) = reopen(cx, dir.path(), &demo);
    assert!(!shown(cx, &view, "Publish docs"));
    assert!(shown(cx, &view, "Initial commit"));
    assert!(shown(cx, &view, "Fresh work"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("show-all-refs", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let (_handle, view) = reopen(cx, dir.path(), &demo);
    assert!(shown(cx, &view, "Publish docs"));
    let settings = Settings::load(&dir.path().join("settings"));
    assert!(settings.hidden_refs.is_empty());
}

#[gpui_kit::test]
fn the_filter_of_a_repository_leaves_the_others_alone(cx: &mut TestAppContext) {
    let (dir, demo, handle, _view) = open_demo(cx);
    choose(cx, handle, "gh-pages", "Hide");
    let copy = dir.path().join("copy");
    git(
        dir.path(),
        &[
            "clone",
            "-q",
            "--mirror",
            demo.to_str().unwrap(),
            copy.to_str().unwrap(),
        ],
    );
    let (_handle, view) = reopen(cx, dir.path(), &copy);
    assert!(shown(cx, &view, "Publish docs"));
}

#[gpui_kit::test]
fn a_hidden_branch_deleted_in_git_is_forgotten(cx: &mut TestAppContext) {
    let (dir, demo, handle, _view) = open_demo(cx);
    choose(cx, handle, "gh-pages", "Hide");
    let tip = git(&demo, &["rev-parse", "gh-pages"]);
    git(&demo, &["branch", "-q", "-D", "gh-pages"]);
    let (_handle, view) = reopen(cx, dir.path(), &demo);
    assert_eq!(hidden_count(cx, &view), 0);

    git(&demo, &["branch", "gh-pages", &tip]);
    let (_handle, view) = reopen(cx, dir.path(), &demo);
    assert!(shown(cx, &view, "Publish docs"));
}

#[gpui_kit::test]
fn a_hidden_stash_stays_hidden_when_git_renumbers_it(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    let stash = |cx: &mut TestAppContext, view: &Entity<RepoView>, message: &str| {
        cx.update(|cx| {
            view.read(cx)
                .snapshot()
                .unwrap()
                .commits
                .iter()
                .any(|c| c.summary.ends_with(message))
        })
    };
    assert!(stash(cx, &view, "WIP readme tweak"));
    choose(cx, handle, "stash@{0}", "Hide");
    assert!(!stash(cx, &view, "WIP readme tweak"));

    std::fs::write(demo.join("README.md"), "newer\n").unwrap();
    git(&demo, &["stash", "push", "-q", "-m", "WIP newer"]);
    let (_handle, view) = reopen(cx, dir.path(), &demo);
    assert!(stash(cx, &view, "WIP newer"));
    assert!(!stash(cx, &view, "WIP readme tweak"));
    assert_eq!(hidden_count(cx, &view), 1);
}

#[gpui_kit::test]
fn branches_hidden_one_after_the_other_all_go(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, view) = open_demo(cx);
    // The second one comes before the graph without the first.
    view.update(cx, |view, cx| {
        view.hide_ref("gh-pages", cx);
        view.hide_ref("feature/report", cx);
    });
    cx.run_until_parked();
    assert_eq!(hidden_count(cx, &view), 2);
    assert!(!shown(cx, &view, "Publish docs") && !shown(cx, &view, "Report polish"));
    view.update(cx, |view, cx| {
        view.show_all_refs(cx);
        view.hide_ref("gh-pages", cx);
    });
    cx.run_until_parked();
    assert!(!shown(cx, &view, "Publish docs") && shown(cx, &view, "Report polish"));
}

#[gpui_kit::test]
fn a_hidden_branch_shown_again_can_be_reached_at_once(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    choose(cx, handle, "gh-pages", "Hide");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            let refs = &view.snapshot().unwrap().refs;
            let pages = refs.iter().find(|r| r.name == "gh-pages").unwrap().clone();
            view.show_ref("gh-pages", cx);
            view.reveal_ref(&pages, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    let selected = cx.update(|cx| {
        let view = view.read(cx);
        let commits = &view.snapshot().unwrap().commits;
        view.selected_row().map(|row| commits[row].summary.clone())
    });
    assert_eq!(selected.as_deref(), Some("Publish docs"));
}

#[gpui_kit::test]
fn a_branch_hidden_while_the_repository_is_read_stays_hidden(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, view) = open_demo(cx);
    view.update(cx, |view, cx| {
        view.reload(cx);
        view.hide_ref("gh-pages", cx);
        view.reload(cx);
    });
    cx.run_until_parked();
    assert!(!shown(cx, &view, "Publish docs"));
}
