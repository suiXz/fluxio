//! Going back before a rebase of the current branch.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Runs git at `minute`, for the dates of the commits and of the reflog.
fn at(repo: &Path, minute: u32, args: &[&str]) {
    let date = format!("2026-03-02T09:{minute:02}:00+00:00");
    let status = Command::new("git")
        .current_dir(repo)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "{args:?}");
}

fn commit(repo: &Path, minute: u32, file: &str, text: &str, title: &str) {
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", file]);
    at(repo, minute, &["commit", "-q", "-m", title]);
}

/// "One" and "Two" on topic, rebased on "Main work" at 9:10, then `after`.
fn open(cx: &mut TestAppContext, after: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = fluxio_testkit::real_path(dir.path()).join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    commit(&repo, 0, "start.txt", "start\n", "Start");
    git(&repo, &["switch", "-q", "-c", "topic"]);
    commit(&repo, 1, "one.txt", "one\n", "One");
    commit(&repo, 2, "two.txt", "two\n", "Two");
    git(&repo, &["switch", "-q", "main"]);
    commit(&repo, 3, "main.txt", "main\n", "Main work");
    git(&repo, &["switch", "-q", "topic"]);
    git(&repo, &["tag", "old"]);
    at(&repo, 10, &["rebase", "-q", "main"]);
    after(&repo);
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    }
}

impl Fixture {
    fn ask(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.ask_before_rebase(None, window, cx));
        })
        .unwrap();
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

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn labels(&self, cx: &mut TestAppContext, id: &'static str) -> Vec<String> {
        (0..9usize).map_while(|i| self.label(cx, (id, i))).collect()
    }

    fn titles(&self) -> Vec<String> {
        let log = git(&self.repo, &["log", "--format=%s"]);
        log.lines().map(str::to_owned).collect()
    }
}

#[gpui_kit::test]
fn the_commits_made_since_come_along(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        commit(repo, 20, "three.txt", "three\n", "Three");
        commit(repo, 21, "four.txt", "four\n", "Four");
    });
    let before = git(&fixture.repo, &["rev-parse", "HEAD"]);
    fixture.ask(cx);
    assert_eq!(
        fixture.labels(cx, "before-rebase"),
        ["◉ Rebase of 2 commits onto main"]
    );
    assert_eq!(fixture.labels(cx, "since"), ["Four ✓", "Three ✓"]);
    let forecast = fixture.label(cx, "before-forecast").unwrap();
    assert_eq!(forecast, "Putting them back makes no conflict.");
    let notes = fixture.label(cx, "before-notes").unwrap();
    assert_eq!(
        notes,
        "The commit that the rebase brought leaves your branch."
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.titles(), ["Four", "Three", "Two", "One", "Start"]);
    let old = git(&fixture.repo, &["rev-parse", "old"]);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD~2"]), old);
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("topic is back before the rebase"));
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]), before);
}

#[gpui_kit::test]
fn a_commit_can_be_left_out_and_the_changes_stay(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        commit(repo, 20, "three.txt", "three\n", "Three");
        std::fs::write(repo.join("start.txt"), "in progress\n").unwrap();
    });
    fixture.ask(cx);
    fixture.click(cx, ("since-box", 0usize));
    assert_eq!(fixture.labels(cx, "since"), ["Three"]);
    assert_eq!(fixture.label(cx, "before-forecast"), None);
    let notes = fixture.label(cx, "before-notes").unwrap();
    assert!(notes.starts_with("The commit left out stays only in the reflog."));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.titles(), ["Two", "One", "Start"]);
    let text = std::fs::read_to_string(fixture.repo.join("start.txt")).unwrap();
    assert_eq!(text, "in progress\n");
}

#[gpui_kit::test]
fn a_conflict_is_told_before(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        commit(repo, 20, "main.txt", "changed\n", "Change main");
    });
    fixture.ask(cx);
    let forecast = fixture.label(cx, "before-forecast").unwrap();
    assert!(
        forecast.contains("Change main") && forecast.contains("main.txt"),
        "{forecast}"
    );
}

#[gpui_kit::test]
fn a_later_rebase_hides_neither_the_first_nor_the_work_between(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        commit(repo, 20, "three.txt", "three\n", "Three");
        git(repo, &["switch", "-q", "main"]);
        commit(repo, 25, "more.txt", "more\n", "More main");
        git(repo, &["switch", "-q", "topic"]);
        at(repo, 30, &["rebase", "-q", "main"]);
        commit(repo, 40, "four.txt", "four\n", "Four");
        git(repo, &["switch", "-q", "main"]);
        git(repo, &["switch", "-q", "-c", "side"]);
        commit(repo, 41, "side.txt", "side\n", "Side");
        git(repo, &["switch", "-q", "topic"]);
        at(
            repo,
            42,
            &["merge", "-q", "--no-ff", "-m", "Merge side", "side"],
        );
    });
    fixture.ask(cx);
    assert_eq!(
        fixture.labels(cx, "before-rebase"),
        [
            "◉ Rebase of 3 commits onto main",
            "○ Rebase of 2 commits onto main"
        ]
    );
    assert_eq!(fixture.labels(cx, "since"), ["Four ✓"]);
    fixture.click(cx, ("before-rebase", 1usize));
    assert_eq!(fixture.labels(cx, "since"), ["Four ✓", "Three ✓"]);
    let notes = fixture.label(cx, "before-notes").unwrap();
    assert!(notes.contains("A merge made since"), "{notes}");
    assert!(notes.contains("The 2 commits that the rebase"), "{notes}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.titles(), ["Four", "Three", "Two", "One", "Start"]);
}

#[gpui_kit::test]
fn moves_in_a_row_are_one_line_and_an_older_commit_picked_since_is_kept(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        commit(repo, 11, "three.txt", "three\n", "Three");
        for (minute, lines) in [(12, "1{h;d;};2{G;}"), (13, "2{h;d;};3{G;}")] {
            let editor = format!("sequence.editor=sed -i.bak '{lines}'");
            at(repo, minute, &["-c", &editor, "rebase", "-q", "-i", "main"]);
        }
        git(repo, &["switch", "-q", "-c", "other", "old"]);
        commit(repo, 5, "older.txt", "older\n", "Older");
        git(repo, &["switch", "-q", "topic"]);
        at(repo, 50, &["cherry-pick", "other"]);
    });
    assert_eq!(fixture.titles()[..4], ["Older", "One", "Three", "Two"]);
    fixture.ask(cx);
    assert_eq!(
        fixture.labels(cx, "before-rebase"),
        [
            "◉ Commits moved up or down",
            "○ Rebase of 2 commits onto main"
        ]
    );
    assert_eq!(fixture.labels(cx, "since"), ["Older ✓"]);
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.titles()[..4], ["Older", "Three", "Two", "One"]);
}

#[gpui_kit::test]
fn a_pushed_branch_tells_of_the_force_push(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        git(repo, &["init", "-q", "--bare", "../remote"]);
        git(repo, &["remote", "add", "origin", "../remote"]);
        git(repo, &["push", "-q", "-u", "origin", "topic"]);
    });
    fixture.ask(cx);
    let notes = fixture.label(cx, "before-notes").unwrap();
    assert!(notes.contains("you will need a force push"), "{notes}");
    fixture.click(cx, "before-compare");
    assert_eq!(fixture.label(cx, "before-notes"), None);
    let compares = cx.update(|cx| fixture.view.read(cx).comparison().is_some());
    assert!(compares);
}

#[gpui_kit::test]
fn the_reflog_leads_to_its_rebase(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        git(repo, &["switch", "-q", "main"]);
        commit(repo, 25, "more.txt", "more\n", "More main");
        git(repo, &["switch", "-q", "topic"]);
        at(repo, 30, &["rebase", "-q", "main"]);
    });
    cx.update_window(fixture.handle, |_, window, cx| {
        fixture
            .view
            .update(cx, |view, cx| view.open_reflog("topic", window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    fixture.click(cx, ("reflog-before", 1usize));
    assert_eq!(
        fixture.labels(cx, "before-rebase"),
        [
            "○ Rebase of 2 commits onto main",
            "◉ Rebase of 2 commits onto main"
        ]
    );
}

#[gpui_kit::test]
fn a_branch_never_rebased_says_so(cx: &mut TestAppContext) {
    let fixture = open(cx, |repo| {
        git(repo, &["switch", "-q", "main"]);
    });
    fixture.ask(cx);
    let text = fixture.label(cx, ("notification-text", 0usize)).unwrap();
    assert_eq!(text, "The reflog has no rebase of main to go back before.");
}
