//! Several commits picked or reverted at once: banner, refusals and undo.

mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::CommitId;
use fluxio_git::actions::GitAction;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// `side` has four commits: One, Two, Three and Four; Two is in conflict with `main`.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["stash", "-q", "--include-untracked"]);
    git(&demo, &["switch", "-q", "-c", "side"]);
    commit(&demo, "one.txt", "One");
    commit(&demo, "README.md", "Two");
    commit(&demo, "three.txt", "Three");
    commit(&demo, "four.txt", "Four");
    git(&demo, &["switch", "-q", "main"]);
    commit(&demo, "README.md", "Main readme");
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

fn commit(demo: &Path, file: &str, message: &str) {
    std::fs::write(demo.join(file), format!("{message}\n")).unwrap();
    git(demo, &["add", file]);
    git(demo, &["commit", "-q", "-m", message]);
}

/// Runs git as a terminal would; it stops on the way.
fn stopped(demo: &Path, args: &[&str]) {
    let run = std::process::Command::new("git")
        .current_dir(demo)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(!run.status.success());
}

const ALL: &[&str] = &["side~3", "side~2", "side~1", "side"];

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn run(&self, cx: &mut TestAppContext, action: GitAction) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.run_action(action, cx)));
        cx.run_until_parked();
        self.reload(cx);
    }

    fn ids(&self, revs: &[&str]) -> Vec<CommitId> {
        let id = |rev: &&str| CommitId::new(git(&self.demo, &["rev-parse", rev]));
        revs.iter().map(id).collect()
    }

    fn pick(&self, cx: &mut TestAppContext, revs: &[&str]) {
        let commits = self.ids(revs);
        let action = GitAction::CherryPick {
            commits,
            mainline: None,
        };
        self.run(cx, action);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
    }

    fn undo(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.undo_last(cx)));
        cx.run_until_parked();
        self.reload(cx);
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

    fn title(&self, cx: &mut TestAppContext) -> String {
        let title = self.label(cx, ("notification-title", 0usize));
        title.unwrap_or_default()
    }

    /// Subjects of the last commits, newest first.
    fn log(&self, count: usize) -> Vec<String> {
        let count = format!("-{count}");
        let log = git(&self.demo, &["log", &count, "--format=%s"]);
        log.lines().map(str::to_owned).collect()
    }
}

#[gpui_kit::test]
fn a_whole_series_is_undone_at_once(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.pick(cx, &["side~3", "side~1", "side"]);
    assert_eq!(f.log(4), ["Four", "Three", "One", "Main readme"]);
    assert_eq!(f.title(cx), "3 commits copied");
    f.undo(cx);
    assert_eq!(f.log(1), ["Main readme"]);
}

#[gpui_kit::test]
fn a_pushed_series_is_not_undone(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.pick(cx, &["side~3", "side"]);
    git(&f.demo, &["update-ref", "refs/remotes/origin/main", "main"]);
    f.reload(cx);
    f.undo(cx);
    assert_eq!(f.log(3), ["Four", "One", "Main readme"]);
}

#[gpui_kit::test]
fn the_banner_says_how_far_the_series_is(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.pick(cx, ALL);
    let two = f.ids(&["side~2"]).remove(0);
    let banner = f.label(cx, "operation-text").unwrap_or_default();
    let expected = format!(
        "Cherry-pick of {} in progress: 1 file in conflict",
        two.short()
    );
    assert_eq!(banner, expected);
    let note = f.label(cx, "operation-note");
    assert_eq!(
        note.as_deref(),
        Some(
            "Already copied: 1. Still to come after this one: 2. Abort takes the whole series back."
        )
    );
    f.click(cx, "operation-abort");
    assert_eq!(f.label(cx, "operation"), None);
    assert_eq!(f.log(1), ["Main readme"]);
}

#[gpui_kit::test]
fn a_series_with_a_skipped_commit_is_undone_whole(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.pick(cx, ALL);
    f.click(cx, "operation-skip");
    assert_eq!(f.log(4), ["Four", "Three", "One", "Main readme"]);
    f.undo(cx);
    assert_eq!(f.log(1), ["Main readme"]);
}

#[gpui_kit::test]
fn a_series_of_reverts_can_skip_a_commit(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        git(demo, &["switch", "-q", "side"]);
        commit(demo, "README.md", "Later");
    });
    let commits = f.ids(&["side~3", "side~4"]);
    let action = GitAction::Revert {
        commits,
        mainline: None,
    };
    f.run(cx, action);
    let note = f.label(cx, "operation-note").unwrap_or_default();
    assert!(note.starts_with("Already reverted: 0."), "{note}");
    f.click(cx, "operation-skip");
    assert_eq!(f.log(2), ["Revert \"One\"", "Later"]);
}

#[gpui_kit::test]
fn a_changed_file_of_the_series_is_named_with_a_stash(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        std::fs::write(demo.join("three.txt"), "in progress\n").unwrap();
    });
    f.pick(cx, &["side~3", "side~1"]);
    assert_eq!(f.title(cx), "The cherry-pick failed");
    let text = f.label(cx, ("notification-text", 0usize));
    assert!(text.unwrap_or_default().contains("Nothing was done"));
    let files = f.label(cx, ("notification-files", 0usize));
    assert_eq!(files.as_deref(), Some("three.txt"));
    assert!(f.label(cx, ("notification-stash", 0usize)).is_some());
    assert_eq!(f.log(1), ["Main readme"]);
}

#[gpui_kit::test]
fn a_series_blocked_in_the_terminal_can_only_be_aborted(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        std::fs::write(demo.join("three.txt"), "in progress\n").unwrap();
        stopped(demo, &["cherry-pick", "side~3", "side~1", "side"]);
    });
    let three = f.ids(&["side~1"]).remove(0);
    let banner = f.label(cx, "operation-text").unwrap_or_default();
    let expected = format!(
        "Cherry-pick stopped before {} Three: a changed file is in the way",
        three.short()
    );
    assert_eq!(banner, expected);
    for button in [
        "operation-continue",
        "operation-skip",
        "operation-keep-empty",
    ] {
        assert_eq!(f.label(cx, button), None, "{button}");
    }
    let offered = cx.update(|cx| f.view.read(cx).operation_commands());
    let offered: Vec<_> = offered.into_iter().map(|command| command.label).collect();
    assert_eq!(offered, ["Abort"]);
    f.click(cx, "operation-abort");
    assert_eq!(f.label(cx, "operation"), None);
    assert_eq!(f.log(1), ["Main readme"]);
    let kept = std::fs::read_to_string(f.demo.join("three.txt")).unwrap();
    assert_eq!(kept, "in progress\n");
}

#[gpui_kit::test]
fn a_series_goes_on_after_a_commit_made_by_hand(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        stopped(demo, &["cherry-pick", "side~3", "side~2", "side~1"]);
        std::fs::write(demo.join("README.md"), "both\n").unwrap();
        git(demo, &["commit", "-q", "-am", "Mine"]);
    });
    let banner = f.label(cx, "operation-text");
    assert_eq!(
        banner.as_deref(),
        Some("Cherry-pick between two commits, still to come: 1")
    );
    assert_eq!(f.label(cx, "operation-skip"), None);
    f.click(cx, "operation-continue");
    assert_eq!(f.label(cx, "operation"), None);
    assert_eq!(f.log(3), ["Three", "Mine", "One"]);
}
