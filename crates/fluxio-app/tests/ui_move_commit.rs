//! Moving a commit up or down the graph.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn commit(repo: &Path, file: &str, text: &str, title: &str) {
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-q", "-m", title]);
}

/// Four commits: "Start", "Add a", "Add b", then "Change b", which needs the one before.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = fluxio_testkit::real_path(dir.path()).join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    commit(&repo, "start.txt", "start\n", "Start");
    commit(&repo, "a.txt", "a\n", "Add a");
    commit(&repo, "b.txt", "b\n", "Add b");
    commit(&repo, "b.txt", "B\n", "Change b");
    prepare(&repo);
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
    fn select(&self, cx: &mut TestAppContext, title: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            let row = {
                let snapshot = self.view.read(cx).snapshot().unwrap();
                let mut commits = snapshot.commits.iter();
                commits.position(|c| c.summary == title).unwrap()
            };
            window.render_frame(cx);
            window.click(("commit-row", row), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn selected(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let row = view.selected_row().unwrap();
            let commit = view.snapshot().unwrap().commits.get(row).unwrap();
            commit.summary.clone()
        })
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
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

    fn told(&self, cx: &mut TestAppContext, id: usize) -> [String; 2] {
        ["notification-title", "notification-text"].map(|part| self.label(cx, (part, id)).unwrap())
    }

    fn titles(&self) -> Vec<String> {
        let log = git(&self.repo, &["log", "--format=%s"]);
        log.lines().map(str::to_owned).collect()
    }
}

const BEFORE: [&str; 4] = ["Change b", "Add b", "Add a", "Start"];

#[gpui_kit::test]
fn a_commit_goes_up_then_back_with_undo(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    // Not committed: it is still there afterwards.
    std::fs::write(f.repo.join("start.txt"), "being written\n").unwrap();
    f.select(cx, "Add a");
    f.press(cx, "alt-up");
    assert_eq!(f.titles(), ["Change b", "Add a", "Add b", "Start"]);
    let text = "“Add a” is now above “Add b”.";
    assert_eq!(f.told(cx, 0), ["Commit moved", text]);
    assert_eq!(f.selected(cx), "Add a");
    let status = git(&f.repo, &["status", "--porcelain"]);
    assert_eq!(status, " M start.txt");
    // Once more, from where it is.
    f.press(cx, "alt-up");
    assert_eq!(f.titles(), ["Add a", "Change b", "Add b", "Start"]);
    assert_eq!(f.selected(cx), "Add a");
    f.press(cx, "alt-up");
    let text = "Already the newest";
    assert_eq!(f.told(cx, 2), ["The commit did not move", text]);
    // Only the last move is undone.
    f.click(cx, ("notification-undo", 1usize));
    assert_eq!(f.titles(), ["Change b", "Add a", "Add b", "Start"]);
}

#[gpui_kit::test]
fn a_commit_goes_down_from_its_menu(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        window.right_click(("commit-row", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label("Move Down").bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.titles(), ["Change b", "Add a", "Add b", "Start"]);
    assert_eq!(f.selected(cx), "Add b");
}

#[gpui_kit::test]
fn a_move_in_conflict_changes_nothing_and_opens_the_plan(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.select(cx, "Add b");
    f.press(cx, "alt-up");
    assert_eq!(f.titles(), BEFORE);
    let [title, text] = f.told(cx, 0);
    assert_eq!(title, "The commit did not move");
    assert!(text.ends_with("conflict in b.txt."), "{text}");
    f.click(cx, ("notification-plan", 0usize));
    let steps = cx.update(|cx| {
        let plan = f.view.read(cx).rebase_plan().unwrap();
        let steps = plan.steps.iter().map(|step| step.summary.clone());
        steps.collect::<Vec<_>>()
    });
    assert_eq!(steps, ["Add b", "Change b"]);
    assert_eq!(f.titles(), BEFORE);
}

#[gpui_kit::test]
fn what_others_will_notice_is_asked_first(cx: &mut TestAppContext) {
    let f = open(cx, |repo| {
        let origin = repo.parent().unwrap().join("origin.git");
        let origin = origin.to_str().unwrap();
        git(repo, &["init", "-q", "--bare", origin]);
        git(repo, &["remote", "add", "origin", origin]);
        git(
            repo,
            &["push", "-q", "-u", "origin", "main~1:refs/heads/main"],
        );
        git(repo, &["branch", "-q", "-u", "origin/main"]);
        git(repo, &["branch", "-q", "here", "main~1"]);
        std::fs::write(repo.join("start.txt"), "staged\n").unwrap();
        git(repo, &["add", "start.txt"]);
    });
    f.select(cx, "Add b");
    f.press(cx, "alt-down");
    assert_eq!(f.titles(), BEFORE);
    let title = f.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Move “Add b”?"));
    let text = f.label(cx, "prompt-text").unwrap();
    let pushed = "2 commits already on origin/main will be made again";
    assert!(text.starts_with(pushed), "{text}");
    assert!(text.contains("Staged"), "{text}");
    f.click(cx, ("move-branches", 0usize));
    f.click(cx, "prompt-confirm");
    assert_eq!(f.titles(), ["Change b", "Add a", "Add b", "Start"]);
    assert_eq!(f.selected(cx), "Add b");
    let here = git(&f.repo, &["log", "-1", "--format=%s", "here"]);
    assert_eq!(here, "Add b");
}

#[gpui_kit::test]
fn a_commit_that_cannot_move_says_why(cx: &mut TestAppContext) {
    let f = open(cx, |repo| {
        git(repo, &["switch", "-q", "-c", "side", "main~2"]);
        commit(repo, "side.txt", "side\n", "On the side");
        git(repo, &["switch", "-q", "main"]);
        git(repo, &["merge", "-q", "--no-ff", "-m", "Merge", "side"]);
        commit(repo, "c.txt", "c\n", "Add c");
        git(repo, &["switch", "-q", "-c", "other"]);
        commit(repo, "d.txt", "d\n", "Elsewhere");
        git(repo, &["switch", "-q", "main"]);
    });
    f.select(cx, "Add c");
    f.press(cx, "alt-down");
    assert_eq!(f.told(cx, 0)[1], "A merge is below");
    f.select(cx, "Start");
    f.press(cx, "alt-down");
    assert_eq!(f.told(cx, 1)[1], "Nothing comes before this commit.");
    f.select(cx, "Elsewhere");
    f.press(cx, "alt-up");
    assert_eq!(f.told(cx, 2)[1], "Not in main");
}
