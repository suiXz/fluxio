mod common;

use std::path::{Path, PathBuf};

use common::{choose_in_menu, git, open_demo, resize, with_git};
use fluxio_app::settings::Settings;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::actions::PullMode;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Opens the demo repository once `prepare` has changed it.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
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

/// Makes `main` follow `origin/main`, with one commit to push.
fn follow(demo: &Path) {
    let upstream = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(demo, &upstream);
}

/// Fluxio's git commits for merges and rebases, and a test machine may have no name for that.
fn identity(demo: &Path) {
    git(demo, &["config", "user.name", "Test"]);
    git(demo, &["config", "user.email", "test@example.test"]);
}

/// `main` and `origin/main` both have commits of their own.
fn diverged(demo: &Path) {
    follow(demo);
    identity(demo);
    push_elsewhere(demo);
}

fn push_elsewhere(demo: &Path) {
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    for message in ["Elsewhere 1", "Elsewhere 2"] {
        git(&other, &["commit", "-q", "--allow-empty", "-m", message]);
    }
    git(&other, &["push", "-q", "origin", "main"]);
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        // The files are read once the window is drawn.
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(keys, cx);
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

    /// Title and text of a notification.
    fn said(&self, cx: &mut TestAppContext, id: usize) -> (String, String) {
        let title = self.label(cx, ("notification-title", id));
        let text = self.label(cx, ("notification-text", id));
        (title.unwrap_or_default(), text.unwrap_or_default())
    }

    /// The commit selected in the list.
    fn selected(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let snapshot = view.snapshot()?;
            Some(
                snapshot.commits[view.selected_row()?]
                    .id
                    .as_str()
                    .to_owned(),
            )
        })
    }

    /// The commit checked out, as the graph shows it.
    fn head(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot()?;
            Some(
                snapshot.commits[snapshot.head_row()?]
                    .id
                    .as_str()
                    .to_owned(),
            )
        })
    }

    fn select(&self, cx: &mut TestAppContext, id: &str) {
        cx.update(|cx| {
            self.view.update(cx, |view, cx| {
                let snapshot = view.snapshot().unwrap();
                let row = snapshot.commits.iter().position(|c| c.id.as_str() == id);
                view.select_row(row.unwrap(), cx);
            })
        });
        cx.run_until_parked();
    }

    fn on_origin(&self, branch: &str) -> String {
        let origin = self.demo.parent().unwrap().join("origin.git");
        git(&origin, &["log", "-1", "--format=%s", branch])
    }
}

fn pair(title: &str, text: &str) -> (String, String) {
    (title.into(), text.into())
}

#[gpui_kit::test]
fn the_toolbar_tells_where_the_branch_is(cx: &mut TestAppContext) {
    let fixture = open(cx, follow);
    let label = |cx: &mut TestAppContext, id: &'static str| fixture.label(cx, id).unwrap();
    assert_eq!(label(cx, "toolbar-branch"), "main");
    assert_eq!(label(cx, "toolbar-upstream"), "follows origin/main");
    assert_eq!(label(cx, "pull"), "Pull");
    assert_eq!(label(cx, "push"), "Push ↑1");
    assert_eq!(label(cx, "counts:main"), "↑1");
    assert_eq!(fixture.label(cx, "counts:gh-pages"), None);

    git(&fixture.demo, &["switch", "-q", "gh-pages"]);
    fixture.reload(cx);
    assert_eq!(label(cx, "toolbar-branch"), "gh-pages");
    assert_eq!(label(cx, "toolbar-upstream"), "follows no remote branch");
}

#[gpui_kit::test]
fn a_push_sends_the_commits_and_says_how_many(cx: &mut TestAppContext) {
    let fixture = open(cx, follow);
    fixture.click(cx, "push");
    let said = fixture.said(cx, 0);
    assert_eq!(said, pair("Push done", "1 commit sent to origin/main."));
    assert_eq!(fixture.on_origin("main"), "Local work not pushed");
    assert_eq!(fixture.label(cx, "push").as_deref(), Some("Push"));
    fixture.click(cx, "push");
    let said = fixture.said(cx, 1);
    assert_eq!(said, pair("Nothing to push", "main is up to date."));
}

#[gpui_kit::test]
fn the_first_push_creates_the_branch_and_follows_it(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["switch", "-q", "gh-pages"]);
    });
    fixture.click(cx, "push");
    let said = fixture.said(cx, 0);
    let text = "1 commit sent to origin/gh-pages.";
    assert_eq!(said, pair("Branch created on origin", text));
    let follows = fixture.label(cx, "toolbar-upstream");
    assert_eq!(follows.as_deref(), Some("follows origin/gh-pages"));
}

#[gpui_kit::test]
fn a_branch_started_from_main_is_not_pushed_to_main(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(
            demo,
            &["switch", "-q", "-c", "new", "--track", "origin/main"],
        );
        git(demo, &["commit", "-q", "--allow-empty", "-m", "New"]);
    });
    let before = fixture.on_origin("main");
    fixture.click(cx, "push");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Where should new go?"));
    let own = fixture.label(cx, "push-own").unwrap();
    assert!(own.starts_with("To origin/new\nIts own branch, created on origin."));
    let followed = fixture.label(cx, "push-followed").unwrap();
    assert_eq!(
        followed,
        "To origin/main\n1 commit goes straight into main."
    );
    // Neither is taken in passing.
    fixture.press(cx, "enter");
    assert!(fixture.label(cx, "push-own").is_some());
    fixture.click(cx, "push-own");
    assert_eq!(fixture.on_origin("new"), "New");
    assert_eq!(fixture.on_origin("main"), before);
    // It follows its own branch from then on.
    git(
        &fixture.demo,
        &["commit", "-q", "--allow-empty", "-m", "Next"],
    );
    fixture.reload(cx);
    fixture.click(cx, "push");
    assert_eq!(fixture.on_origin("new"), "Next");
}

#[gpui_kit::test]
fn a_branch_pushed_to_the_one_it_follows_is_not_asked_about_again(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        let new = ["switch", "-q", "-c", "new", "--track", "origin/main"];
        git(demo, &new);
        git(demo, &["commit", "-q", "--allow-empty", "-m", "New"]);
    });
    fixture.click(cx, "push");
    fixture.click(cx, "push-followed");
    assert_eq!(fixture.on_origin("main"), "New");
    git(
        &fixture.demo,
        &["commit", "-q", "--allow-empty", "-m", "Next"],
    );
    fixture.reload(cx);
    fixture.click(cx, "push");
    assert_eq!(fixture.label(cx, "prompt-title"), None);
    assert_eq!(fixture.on_origin("main"), "Next");
    // A force push goes there too.
    choose_in_menu(cx, fixture.handle, "push-menu", "Force push…");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Force push new to origin/main?"));
}

#[gpui_kit::test]
fn a_pull_says_what_it_brought(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        follow(demo);
        git(demo, &["push", "-q", "origin", "main"]);
        push_elsewhere(demo);
    });
    fixture.click(cx, "pull");
    assert_eq!(fixture.said(cx, 0), pair("Pull done", "2 new commits."));
    let last = git(&fixture.demo, &["log", "-1", "--format=%s"]);
    assert_eq!(last, "Elsewhere 2");
    fixture.click(cx, "pull");
    let said = fixture.said(cx, 1);
    assert_eq!(said, pair("Nothing to pull", "The branch is up to date."));
}

#[gpui_kit::test]
fn a_refused_push_offers_the_pull(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    fixture.click(cx, "push");
    assert_eq!(fixture.said(cx, 0).0, "The push failed");
    assert_eq!(fixture.on_origin("main"), "Elsewhere 2");
    fixture.click(cx, ("notification-pull", 0usize));
    // Merged: the commit of the merge is to push too.
    assert_eq!(fixture.said(cx, 1), pair("Pull done", "2 new commits."));
    assert_eq!(fixture.label(cx, "counts:main").as_deref(), Some("↑2"));
}

#[gpui_kit::test]
fn the_pull_menu_chooses_how_this_repository_pulls(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    assert_eq!(fixture.label(cx, "pull-mode"), None);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    assert_eq!(fixture.said(cx, 0), pair("Pull done", "2 new commits."));
    let log = git(&fixture.demo, &["log", "-3", "--format=%s"]);
    assert_eq!(log, "Local work not pushed\nElsewhere 2\nElsewhere 1");
    assert_eq!(fixture.label(cx, "pull-mode").as_deref(), Some("rebase"));
    let settings = Settings::load(&fixture._dir.path().join("settings"));
    let modes: Vec<&String> = settings.pull_modes.values().collect();
    assert_eq!(modes, ["rebase"]);
    assert_eq!(PullMode::from_code(modes[0]), Some(PullMode::Rebase));
    // Back to the start: nothing is shown on the button.
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (merge if needed)");
    assert_eq!(fixture.label(cx, "pull-mode"), None);
}

#[gpui_kit::test]
fn a_rebase_refused_for_changed_files_offers_to_put_them_aside(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        diverged(demo);
        std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    });
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    assert_eq!(fixture.said(cx, 0).0, "The pull failed");
    let last = git(&fixture.demo, &["log", "-1", "--format=%s"]);
    assert_eq!(last, "Local work not pushed");
    fixture.click(cx, ("notification-stash-pull", 0usize));
    assert_eq!(fixture.said(cx, 1), pair("Pull done", "2 new commits."));
    let log = git(&fixture.demo, &["log", "-2", "--format=%s"]);
    assert_eq!(log, "Local work not pushed\nElsewhere 2");
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
}

#[gpui_kit::test]
fn a_rebase_pull_moves_the_selection_to_the_new_head(cx: &mut TestAppContext) {
    // The demo's stashes start from the local commit: it stays in the graph once rebased.
    let fixture = open(cx, diverged);
    assert_eq!(fixture.selected(cx), fixture.head(cx));
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    assert_eq!(fixture.said(cx, 0), pair("Pull done", "2 new commits."));
    let head = git(&fixture.demo, &["rev-parse", "HEAD"]);
    assert_eq!(fixture.head(cx), Some(head.clone()));
    assert_eq!(fixture.selected(cx), Some(head));
}

#[gpui_kit::test]
fn a_pull_keeps_a_commit_chosen_elsewhere(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    let other = git(&fixture.demo, &["rev-parse", "main~2"]);
    fixture.select(cx, &other);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    assert_eq!(fixture.said(cx, 0), pair("Pull done", "2 new commits."));
    assert_eq!(fixture.selected(cx), Some(other));
}

#[gpui_kit::test]
fn a_fast_forward_pull_offers_merge_and_rebase_once_diverged(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (fast-forward only)");
    assert_eq!(fixture.said(cx, 0).0, "The pull failed");
    assert_eq!(fixture.label(cx, "pull-mode").as_deref(), Some("ff"));
    let last = git(&fixture.demo, &["log", "-1", "--format=%s"]);
    assert_eq!(last, "Local work not pushed");
    assert!(fixture.label(cx, ("notification-merge", 0usize)).is_some());
    fixture.click(cx, ("notification-rebase", 0usize));
    assert_eq!(fixture.said(cx, 1), pair("Pull done", "2 new commits."));
    let log = git(&fixture.demo, &["log", "-2", "--format=%s"]);
    assert_eq!(log, "Local work not pushed\nElsewhere 2");
    // Done once: the button keeps its choice.
    assert_eq!(fixture.label(cx, "pull-mode").as_deref(), Some("ff"));
}

#[gpui_kit::test]
fn the_branch_button_starts_from_the_current_commit(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.click(cx, "new-branch");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("from-here", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let current = git(&fixture.demo, &["branch", "--show-current"]);
    assert_eq!(current, "from-here");
}

#[gpui_kit::test]
fn pop_takes_the_newest_stash(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.click(cx, "stash-pop");
    assert_eq!(fixture.said(cx, 0).0, "Pop done");
    let left = git(&fixture.demo, &["stash", "list", "--format=%s"]);
    assert_eq!(left, "On main: WIP notes");
    let status = git(&fixture.demo, &["status", "--short"]);
    assert_eq!(status.trim(), "M README.md");
}

#[gpui_kit::test]
fn buttons_without_anything_to_do_are_off(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["stash", "clear"]);
        git(demo, &["switch", "-q", "--detach"]);
    });
    for id in ["pull", "push", "stash-push", "stash-pop"] {
        fixture.click(cx, id);
    }
    assert_eq!(fixture.said(cx, 0), pair("", ""));
    assert_eq!(fixture.label(cx, "prompt"), None);
}

#[gpui_kit::test]
fn every_button_fits_in_a_narrow_window(cx: &mut TestAppContext) {
    let name = "feature/a-branch-with-a-very-long-name-that-cannot-fit-next-to-the-buttons";
    let fixture = open(cx, |demo| {
        git(
            demo,
            &["switch", "-q", "-c", name, "--track", "origin/main"],
        );
        git(demo, &["commit", "-q", "--allow-empty", "-m", "New"]);
    });
    resize(cx, fixture.handle, 800., 600.);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let mut left = window.find("toolbar-branch").bounds().right();
        let ids = [
            "pull",
            "pull-menu",
            "push",
            "new-branch",
            "stash-push",
            "stash-pop",
        ];
        for id in ids {
            let button = window.find(id).bounds();
            assert!(button.left() >= left, "{id} covers what is before it");
            assert!(button.size.width > gpui_kit::px(10.), "{id}");
            left = button.right();
        }
        assert!(left <= gpui_kit::px(800.), "{left:?}");
        let toolbar = window.find("toolbar").bounds();
        let list = window.find("commit-list").bounds();
        assert!(list.top() >= toolbar.bottom());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_force_push_says_which_commits_it_removes(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    // Not fetched yet: as far as this computer knows, nothing would be lost.
    choose_in_menu(cx, fixture.handle, "push-menu", "Force push…");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Force push main to origin/main?"));
    let text = fixture.label(cx, "prompt-text");
    assert_eq!(
        text.as_deref(),
        Some("No commit will be removed from origin/main.")
    );
    fixture.click(cx, "prompt-confirm");
    // The server has commits never seen here: nothing is sent.
    assert_eq!(fixture.said(cx, 0).0, "The push failed");
    assert_eq!(fixture.on_origin("main"), "Elsewhere 2");
    fixture.click(cx, ("notification-fetch", 0usize));

    choose_in_menu(cx, fixture.handle, "push-menu", "Force push…");
    let removed = fixture.label(cx, "prompt-list").unwrap();
    let subjects: Vec<&str> = removed
        .lines()
        .map(|l| l.split_once(' ').unwrap().1)
        .collect();
    assert_eq!(subjects, ["Elsewhere 2", "Elsewhere 1"]);
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.on_origin("main"), "Local work not pushed");
    let said = fixture.said(cx, 2);
    assert_eq!(said, pair("Force push done", "origin/main now holds main."));
}

#[gpui_kit::test]
fn a_refused_push_offers_the_force_push(cx: &mut TestAppContext) {
    let fixture = open(cx, diverged);
    fixture.click(cx, "push");
    fixture.click(cx, ("notification-force-push", 0usize));
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Force push main to origin/main?"));
    fixture.click(cx, "prompt-cancel");
    assert_eq!(fixture.on_origin("main"), "Elsewhere 2");
}

#[gpui_kit::test]
fn a_stopped_fetch_ends_at_once_and_says_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        follow(demo);
        push_elsewhere(demo);
        // The remote takes its time: only the stop can end the fetch early.
        git(
            demo,
            &[
                "config",
                "remote.origin.uploadpack",
                "sleep 30; git-upload-pack",
            ],
        );
    });
    let before = git(&fixture.demo, &["rev-parse", "origin/main"]);
    let started = std::time::Instant::now();
    cx.update(|cx| {
        fixture.view.update(cx, |view, cx| {
            view.fetch(cx);
            assert!(view.is_on_network());
            view.stop_network();
        })
    });
    cx.run_until_parked();
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    cx.update(|cx| assert!(!fixture.view.read(cx).is_on_network()));
    assert_eq!(git(&fixture.demo, &["rev-parse", "origin/main"]), before);
    assert_eq!(fixture.said(cx, 0), pair("", ""));
}
