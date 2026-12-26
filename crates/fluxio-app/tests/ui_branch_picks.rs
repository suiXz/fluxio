mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, resize, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn commit(repo: &Path, text: &str) {
    git(repo, &["commit", "-q", "--allow-empty", "-m", text]);
}

/// On `main`: `done` and `sent`, already merged, the second one on `origin` too; `alone`, with two
/// commits of its own; and `used`, open in a worktree.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let (repo, origin) = (dir.path().join("repo"), dir.path().join("origin.git"));
    std::fs::create_dir(&repo).unwrap();
    git(dir.path(), &["init", "-q", "--bare", "origin.git"]);
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    git(
        &repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    commit(&repo, "First");
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["switch", "-q", "-c", "alone"]);
    commit(&repo, "Only here");
    commit(&repo, "Only here too");
    git(&repo, &["switch", "-q", "main"]);
    git(&repo, &["branch", "-q", "done"]);
    git(&repo, &["branch", "-q", "sent"]);
    git(&repo, &["push", "-q", "-u", "origin", "sent"]);
    git(&repo, &["worktree", "add", "-q", "../review", "-b", "used"]);
    commit(&repo, "Next");
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    cx.update(fluxio_app::git_choice::search_again);
    resize(cx, handle, 1400., 900.);
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    }
}

impl Fixture {
    fn window<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> R,
    ) -> R {
        let done = cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        done.unwrap()
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        self.window(cx, |window, cx| window.click(id, cx));
    }

    fn click_with(&self, cx: &mut TestAppContext, branch: &str, keys: Modifiers) {
        let id = ElementId::Name(format!("ref:{branch}").into());
        self.window(cx, |window, cx| {
            window.change_modifiers(keys, cx);
            window.click(id, cx);
            window.change_modifiers(Modifiers::default(), cx);
        });
    }

    fn has(&self, cx: &mut TestAppContext, label: &str) -> bool {
        self.window(cx, |window, _| window.try_find_by_label(label).is_some())
    }

    fn sees(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        self.window(cx, |window, _| window.try_find(id).is_some())
    }

    fn picked(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let view = self.view.read(cx);
            view.picked_branches().map(|r| r.name.clone()).collect()
        })
    }

    fn branches(&self) -> Vec<String> {
        let list = git(&self.repo, &["branch", "--format=%(refname:short)"]);
        list.lines().map(str::to_owned).collect()
    }
}

fn adding(cx: &mut TestAppContext) -> Modifiers {
    cx.update(|cx| Modifiers::secondary_key(cx))
}

#[gpui_kit::test]
fn branches_are_added_one_by_one_or_all_between_two(cx: &mut TestAppContext) {
    let f = open(cx);
    let add = adding(cx);
    f.click_with(cx, "alone", add);
    assert!(!f.sees(cx, "branches-title"));
    f.click_with(cx, "sent", add);
    // The current branch is never one of them.
    f.click_with(cx, "main", add);
    assert_eq!(f.picked(cx), ["alone", "sent"]);
    assert!(f.has(cx, "2 branches selected"));
    f.click_with(cx, "alone", add);
    assert_eq!(f.picked(cx), ["sent"]);
    f.click_with(cx, "alone", Modifiers::default());
    assert!(f.picked(cx).is_empty());
    f.click_with(cx, "sent", Modifiers::shift());
    assert_eq!(f.picked(cx), ["alone", "done", "sent"]);
    f.window(cx, |window, cx| window.press("escape", cx));
    assert!(f.picked(cx).is_empty());
}

#[gpui_kit::test]
fn the_merged_ones_are_chosen_at_once(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "pick-merged");
    assert_eq!(f.picked(cx), ["done", "sent"]);
    assert!(f.has(cx, "done — Already in main"));
}

#[gpui_kit::test]
fn the_window_says_what_is_lost_and_undo_brings_them_all_back(cx: &mut TestAppContext) {
    let f = open(cx);
    let before = f.branches();
    let alone = git(&f.repo, &["rev-parse", "alone"]);
    f.click_with(cx, "alone", Modifiers::default());
    f.click_with(cx, "used", Modifiers::shift());
    assert!(f.has(cx, "alone — 2 commits are only on this branch"));
    assert!(f.has(cx, "used — Open in the worktree review"));
    f.click(cx, "branches-delete");
    assert!(f.has(cx, "used stays: a worktree uses it."));
    assert!(f.has(cx, "2 commits will be on no branch any more."));
    f.click(cx, "prompt-confirm");
    assert_eq!(f.branches(), ["main", "used"]);
    // Left on the server unless asked.
    assert_ne!(
        git(&f.repo, &["ls-remote", "origin", "refs/heads/sent"]),
        ""
    );
    assert!(f.has(cx, "3 branches deleted"));
    f.click(cx, ("notification-undo", 0usize));
    assert_eq!(f.branches(), before);
    assert_eq!(git(&f.repo, &["rev-parse", "alone"]), alone);
}

#[gpui_kit::test]
fn they_leave_the_server_too_when_asked(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "pick-merged");
    f.click(cx, "branches-delete");
    f.click(cx, ("branches-remote", 0usize));
    f.click(cx, "prompt-confirm");
    let sent = || git(&f.repo, &["ls-remote", "origin", "refs/heads/sent"]);
    assert_eq!(sent(), "");
    assert!(!f.branches().contains(&"sent".to_owned()));
    f.click(cx, ("notification-undo", 0usize));
    assert_ne!(sent(), "");
    assert!(f.branches().contains(&"sent".to_owned()));
}
