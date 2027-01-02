//! The graph reduced to the current branch: its button, its line and what it remembers.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::settings::Settings;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// On `feature/report`, which `main` does not have.
fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    git(&demo, &["stash", "-q", "--include-untracked"]);
    git(&demo, &["switch", "-q", "feature/report"]);
    let f = Fixture {
        dir,
        demo,
        handle,
        view,
    };
    f.reload(cx);
    f
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Clicks an entry of the open menu.
    fn choose(&self, cx: &mut TestAppContext, label: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn row(&self, cx: &mut TestAppContext, summary: &str) -> Option<usize> {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary)
        })
    }

    fn banner(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, "graph-focus-banner")
    }
}

#[gpui_kit::test]
fn the_button_reduces_the_graph_and_the_line_gives_it_back(cx: &mut TestAppContext) {
    let f = open(cx);
    assert_eq!(f.banner(cx), None);
    f.click(cx, "graph-focus");
    assert!(f.row(cx, "Publish docs").is_none());
    assert!(f.row(cx, "Topic a").is_none());
    assert!(f.row(cx, "Report polish").is_some());
    let banner = f.banner(cx).unwrap();
    assert!(banner.starts_with("feature/report, "), "{banner}");
    assert!(banner.ends_with(" commits since main"), "{banner}");
    assert_eq!(f.label(cx, "graph-focus"), None, "one way at a time");
    let merge = f.row(cx, "Merge topics a, b and c").unwrap();
    let folded = f.label(cx, ("commit-folded", merge));
    assert_eq!(folded.as_deref(), Some("3 folded commits"));
    f.click(cx, "show-whole-graph");
    assert_eq!(f.banner(cx), None);
    assert!(f.row(cx, "Publish docs").is_some());
}

#[gpui_kit::test]
fn the_merged_branches_come_from_the_menu(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "graph-focus");
    f.click(cx, "graph-base");
    f.choose(cx, "Show the Merged Branches");
    assert!(f.row(cx, "Topic a").is_some());
    assert!(f.row(cx, "Publish docs").is_none());
}

#[gpui_kit::test]
fn the_base_of_a_branch_is_remembered(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "graph-focus");
    let choose = |cx: &mut TestAppContext, base: Option<&str>| {
        cx.update(|cx| f.view.update(cx, |view, cx| view.choose_base(base, cx)));
        cx.run_until_parked();
    };
    choose(cx, Some("refs/heads/gh-pages"));
    assert!(f.banner(cx).unwrap().ends_with(" since gh-pages"));
    // Another branch keeps its own.
    git(&f.demo, &["switch", "-q", "feature/export"]);
    f.reload(cx);
    let banner = f.banner(cx).unwrap();
    assert!(banner.starts_with("feature/export, ") && banner.ends_with(" since main"));
    git(&f.demo, &["switch", "-q", "feature/report"]);
    // So does the next window.
    let reader = Arc::new(fluxio_git::GixRepository::open(&f.demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &f.demo, &f.dir.path().join("settings"));
    let again = Fixture { handle, view, ..f };
    assert!(again.banner(cx).unwrap().ends_with(" since gh-pages"));
    // The one found takes its place again, from the menu.
    again.click(cx, "graph-base");
    again.choose(cx, "main (found by Fluxio)");
    assert!(again.banner(cx).unwrap().ends_with(" since main"));
}

#[gpui_kit::test]
fn a_main_branch_only_says_what_is_folded(cx: &mut TestAppContext) {
    let f = open(cx);
    git(&f.demo, &["switch", "-q", "main"]);
    f.reload(cx);
    f.click(cx, "graph-focus");
    assert_eq!(f.banner(cx).as_deref(), Some("main"));
    let width = cx.update(|cx| f.view.read(cx).snapshot().unwrap().graph.width());
    assert!(width <= 2, "{width}");
}

#[gpui_kit::test]
fn the_refs_hidden_by_hand_are_so_again_afterwards(cx: &mut TestAppContext) {
    let f = open(cx);
    cx.update(|cx| f.view.update(cx, |view, cx| view.hide_ref("gh-pages", cx)));
    cx.run_until_parked();
    assert_eq!(f.label(cx, "graph-filter").as_deref(), Some("1 ref hidden"));
    f.click(cx, "graph-focus");
    assert_eq!(f.label(cx, "graph-filter"), None);
    f.click(cx, "show-whole-graph");
    assert_eq!(f.label(cx, "graph-filter").as_deref(), Some("1 ref hidden"));
    assert!(f.row(cx, "Publish docs").is_none());
    // Hiding one more by hand is about the whole graph.
    f.click(cx, "graph-focus");
    cx.update(|cx| f.view.update(cx, |view, cx| view.hide_ref("topic/a", cx)));
    cx.run_until_parked();
    assert_eq!(f.banner(cx), None);
    let settings = Settings::load(&f.dir.path().join("settings"));
    assert!(settings.graph_focus.is_empty());
}
