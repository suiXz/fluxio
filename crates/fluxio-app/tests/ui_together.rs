//! What several commits change together, in the side panel.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// `side` has One, Two, One again, which needs One, and Three.
fn open(cx: &mut TestAppContext) -> Fixture {
    let (_dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["stash", "-q", "--include-untracked"]);
    git(&demo, &["switch", "-q", "-c", "side"]);
    for (file, text, message) in [
        ("1.txt", "one\n", "One"),
        ("2.txt", "two\n", "Two"),
        ("1.txt", "again\n", "One again"),
        ("3.txt", "three\n", "Three"),
    ] {
        std::fs::write(demo.join(file), text).unwrap();
        git(&demo, &["add", file]);
        git(&demo, &["commit", "-q", "-m", message]);
    }
    let f = Fixture {
        _dir,
        demo,
        handle,
        view,
    };
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    f.wait(cx);
    f
}

impl Fixture {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// Lets the changes be read.
    fn wait(&self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            self.draw(cx);
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
    }

    fn row(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary).unwrap()
        })
    }

    fn take(&self, cx: &mut TestAppContext, summaries: &[&str]) {
        for (i, summary) in summaries.iter().enumerate() {
            let row = self.row(cx, summary);
            cx.update(|cx| {
                self.view.update(cx, |view, cx| match i {
                    0 => view.select_row(row, cx),
                    _ => view.toggle_row(row, cx),
                })
            });
        }
        self.wait(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        self.wait(cx);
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

    fn files(&self, cx: &mut TestAppContext) -> Vec<String> {
        let files = (0..20usize).map_while(|i| self.label(cx, ("detail-file", i)));
        files.collect()
    }

    /// The file of the open diff, and how many hunks it has.
    fn diff(&self, cx: &mut TestAppContext) -> Option<(String, usize)> {
        cx.update(|cx| {
            let diff = &self.view.read(cx).diff_document()?.diff;
            Some((diff.path.clone(), diff.hunks.len()))
        })
    }
}

#[gpui_kit::test]
fn several_commits_show_what_they_change_together(cx: &mut TestAppContext) {
    let f = open(cx);
    f.take(cx, &["One", "Two", "One again"]);
    assert_eq!(f.files(cx), ["1.txt", "2.txt"]);
    let scope = f.label(cx, "together-scope");
    let net = "The end result of these commits, taken together.";
    assert_eq!(scope.as_deref(), Some(net));
    assert_eq!(f.label(cx, "together-total").as_deref(), Some("2 added"));
    // The commits stay listed above.
    assert!(f.label(cx, ("selected-commit", 2usize)).is_some());
    f.click(cx, ("detail-file", 0usize));
    assert_eq!(f.diff(cx), Some(("1.txt".to_owned(), 1)));
}

#[gpui_kit::test]
fn commits_apart_say_what_is_left_out(cx: &mut TestAppContext) {
    let f = open(cx);
    f.take(cx, &["One", "Three"]);
    assert_eq!(f.files(cx), ["1.txt", "3.txt"]);
    let scope = f.label(cx, "together-scope");
    let apart = "Without the 2 commits between them.";
    assert_eq!(scope.as_deref(), Some(apart));
    assert_eq!(f.label(cx, "together-needs"), None);
    // Nothing moved.
    assert_eq!(git(&f.demo, &["status", "--porcelain"]), "");
}

#[gpui_kit::test]
fn a_missing_commit_is_named_and_added(cx: &mut TestAppContext) {
    let f = open(cx);
    f.take(cx, &["Fix date format", "One again"]);
    let needs = f.label(cx, "together-needs").unwrap();
    let why = "1.txt: these commits build on “One”, which is not selected.";
    assert_eq!(needs, why);
    let mixed = f.label(cx, ("together-mixed", 0usize));
    assert_eq!(mixed.as_deref(), Some("1.txt, mixed"));
    assert!(!f.files(cx).contains(&"1.txt".to_owned()));
    f.click(cx, "together-add");
    assert_eq!(f.label(cx, "together-needs"), None);
    assert!(f.files(cx).contains(&"1.txt".to_owned()));
    let one = f.row(cx, "One");
    cx.update(|cx| assert!(f.view.read(cx).chosen_rows().contains(&one)));
}

#[gpui_kit::test]
fn the_diff_leaves_with_its_selection(cx: &mut TestAppContext) {
    let f = open(cx);
    f.take(cx, &["One", "Three", "Two"]);
    f.click(cx, ("detail-file", 0usize));
    assert!(f.diff(cx).is_some());
    f.click(cx, ("selection-remove", 0usize));
    assert_eq!(f.diff(cx), None);
    assert_eq!(f.files(cx), ["1.txt", "2.txt"]);
}

#[gpui_kit::test]
fn commits_that_undo_each_other_change_nothing(cx: &mut TestAppContext) {
    let f = open(cx);
    git(&f.demo, &["revert", "--no-edit", "HEAD"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    f.wait(cx);
    f.take(cx, &["Three", "Revert \"Three\""]);
    let total = f.label(cx, "together-total");
    assert_eq!(total.as_deref(), Some("Nothing changes in the end."));
    assert_eq!(f.files(cx), [""; 0]);
}

#[gpui_kit::test]
fn the_history_of_a_file_starts_from_the_newest_commit(cx: &mut TestAppContext) {
    let f = open(cx);
    f.take(cx, &["One", "Two", "One again"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.open_history("1.txt", cx)));
    f.wait(cx);
    let current = cx.update(|cx| {
        let history = f.view.read(cx).file_history().unwrap();
        history.commits().next().unwrap().clone()
    });
    let newest = git(&f.demo, &["log", "--format=%H", "--grep", "One again"]);
    assert_eq!(current.as_str(), newest.trim());
}

#[gpui_kit::test]
fn without_git_it_says_so(cx: &mut TestAppContext) {
    let f = open(cx);
    cx.update(|cx| cx.set_global(fluxio_app::git_choice::GitSearch::default()));
    std::fs::remove_dir_all(f.demo.join(".git/objects")).unwrap();
    f.take(cx, &["One", "Three"]);
    let scope = f.label(cx, "together-scope");
    let untold = "Fluxio could not read what these commits change together.";
    assert_eq!(scope.as_deref(), Some(untold));
}
