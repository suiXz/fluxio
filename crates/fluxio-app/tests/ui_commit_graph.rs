//! The commit-graph: offered once on a long history, and always there in the Repository menu.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, menu_items, open_repo, with_git};
use fluxio_app::settings::Settings;
use fluxio_app::ui::actions::install_menus;
use fluxio_app::ui::commit_graph::OfferAbove;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use fluxio_testkit::make_demo;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

const OFFER: &str = "Open this repository faster?";
const CREATED: &str = "Commit-graph created";

struct Fixture {
    settings: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// A window on `root`, where a commit-graph is offered above that many commits.
fn open(cx: &mut TestAppContext, root: &Path, settings: &Path, above: usize) -> Fixture {
    cx.update(|cx| cx.set_global(OfferAbove(above)));
    let reader = Arc::new(GixRepository::open(root).unwrap());
    let (handle, view) = open_repo(cx, reader, root, settings);
    cx.update(with_git);
    cx.run_until_parked();
    Fixture {
        settings: settings.to_owned(),
        handle,
        view,
    }
}

fn demo() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    let settings = dir.path().join("settings");
    (dir, demo, settings)
}

fn file(demo: &Path) -> PathBuf {
    demo.join(".git/objects/info/commit-graph")
}

impl Fixture {
    fn shows(&self, cx: &mut TestAppContext, text: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(text).is_some()
        })
        .unwrap()
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn state(&self, cx: &mut TestAppContext) -> String {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let state = window.try_find("commit-graph-state");
            state.and_then(|state| state.label().map(str::to_owned))
        })
        .unwrap()
        .unwrap_or_default()
    }

    fn show(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.show_commit_graph(cx)));
        cx.run_until_parked();
    }

    fn answers(&self) -> usize {
        Settings::load(&self.settings).commit_graph_told.len()
    }
}

const YES: (&str, usize) = ("notification-commit-graph-yes", 0);
const NO: (&str, usize) = ("notification-commit-graph-no", 0);
const CLOSE: (&str, usize) = ("notification-close", 0);

#[gpui_kit::test]
fn it_is_offered_on_a_long_history_and_created_in_a_click(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    let f = open(cx, &demo, &settings, 3);
    assert!(f.shows(cx, OFFER));
    assert_eq!(f.answers(), 0);
    f.click(cx, YES);
    assert!(f.shows(cx, CREATED));
    assert!(!f.shows(cx, OFFER));
    assert!(file(&demo).exists());
    assert_eq!(f.answers(), 1);
    // The command is in the journal, as those of the other actions.
    let ran = f.view.read_with(cx, |view, _| {
        let entries = view.journal().shown(false);
        entries.map(|entry| entry.whole_text()).collect::<String>()
    });
    assert!(ran.contains("commit-graph write --reachable"), "{ran}");
}

#[gpui_kit::test]
fn a_short_history_has_no_offer(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    let f = open(cx, &demo, &settings, 1_000);
    assert!(!f.shows(cx, OFFER));
}

#[gpui_kit::test]
fn nothing_is_offered_when_git_would_not_use_it(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    git(&demo, &["config", "core.commitGraph", "false"]);
    let f = open(cx, &demo, &settings, 3);
    assert!(!f.shows(cx, OFFER));
    f.show(cx);
    assert!(f.state(cx).starts_with("Not possible for this repository"));
    f.click(cx, "commit-graph-write");
    assert!(!file(&demo).exists());
}

#[gpui_kit::test]
fn nothing_is_offered_when_there_is_one(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    git(&demo, &["commit-graph", "write", "--reachable"]);
    let f = open(cx, &demo, &settings, 3);
    assert!(!f.shows(cx, OFFER));
}

#[gpui_kit::test]
fn a_refusal_is_kept_for_all_the_worktrees(cx: &mut TestAppContext) {
    let (dir, demo, settings) = demo();
    let other = fluxio_testkit::real_path(dir.path()).join("other");
    let path = other.to_str().unwrap();
    git(&demo, &["worktree", "add", "-q", "--detach", path]);
    let f = open(cx, &demo, &settings, 3);
    f.click(cx, NO);
    assert!(f.shows(cx, "All right"));
    assert_eq!(f.answers(), 1);
    let f = open(cx, &other, &settings, 3);
    assert!(!f.shows(cx, OFFER));
    assert!(!file(&demo).exists());
}

#[gpui_kit::test]
fn closing_the_offer_is_a_refusal(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    let f = open(cx, &demo, &settings, 3);
    f.click(cx, CLOSE);
    assert_eq!(f.answers(), 1);
    let f = open(cx, &demo, &settings, 3);
    assert!(!f.shows(cx, OFFER));
}

#[gpui_kit::test]
fn the_window_creates_updates_and_deletes_it(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    let f = open(cx, &demo, &settings, 1_000);
    f.show(cx);
    assert!(f.state(cx).starts_with("No commit-graph"));
    f.click(cx, "commit-graph-write");
    assert!(f.state(cx).starts_with("Up to date"), "{}", f.state(cx));
    assert!(file(&demo).exists());

    git(&demo, &["commit", "-q", "--allow-empty", "-m", "later"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert_eq!(
        f.state(cx),
        "Behind\n1 more recent commit is not in it. It shows all the same."
    );
    f.click(cx, "commit-graph-write");
    assert!(f.state(cx).starts_with("Up to date"));

    f.click(cx, "commit-graph-delete");
    assert!(f.state(cx).starts_with("No commit-graph"));
    assert!(!file(&demo).exists());
    // It was deleted on purpose.
    let f = open(cx, &demo, &settings, 3);
    assert!(!f.shows(cx, OFFER));
}

#[gpui_kit::test]
fn a_failure_shows_the_words_of_git(cx: &mut TestAppContext) {
    let (_dir, demo, settings) = demo();
    let f = open(cx, &demo, &settings, 3);
    std::fs::create_dir_all(file(&demo).parent().unwrap()).unwrap();
    std::fs::write(file(&demo).with_extension("lock"), "").unwrap();
    f.click(cx, YES);
    assert!(f.shows(cx, "Cannot create the commit-graph"));
    assert!(!f.shows(cx, CREATED));
    assert!(!file(&demo).exists());
}

#[gpui_kit::test]
fn it_is_in_the_repository_menu(cx: &mut TestAppContext) {
    cx.update(install_menus);
    let items = cx.update(|cx| menu_items(cx, "Repository"));
    assert!(items.contains(&"Git Commit-Graph…".to_owned()), "{items:?}");
}
