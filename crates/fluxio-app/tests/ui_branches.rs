mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{choose_in_menu, git, open_demo};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Opens the demo repository with the git of this computer, or without any.
fn open(cx: &mut TestAppContext, with_git: bool) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    let programs = with_git.then(|| GitProgram {
        path: "git".into(),
        version: "test".into(),
    });
    let programs: Vec<_> = programs.into_iter().collect();
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| GitPrograms {
                lfs: None,
                programs: programs.clone(),
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

fn current(demo: &Path) -> String {
    git(demo, &["branch", "--show-current"])
}

fn branches(demo: &Path) -> Vec<String> {
    let list = git(demo, &["branch", "--format=%(refname:short)"]);
    list.lines().map(str::to_owned).collect()
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Chooses an entry of the menu opened by a right click.
    fn choose(&self, cx: &mut TestAppContext, target: impl Into<ElementId>, entry: &str) {
        let target = target.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(target, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(keys, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// Types a name in the open question, over the one that is there.
    fn type_name(&self, cx: &mut TestAppContext, name: &str) {
        let select_all = "secondary-a";
        self.press(cx, select_all);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(name, cx);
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

    fn selected_summary(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let row = view.selected_row().unwrap();
            view.snapshot().unwrap().commits[row].summary.clone()
        })
    }
}

#[gpui_kit::test]
fn the_menu_switches_to_a_branch_and_selects_its_commit(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    fixture.choose(cx, "ref:gh-pages", "Checkout");
    assert_eq!(current(&fixture.demo), "gh-pages");
    assert_eq!(fixture.selected_summary(cx), "Publish docs");
    assert_eq!(fixture.label(cx, "prompt"), None);
    cx.update(|cx| assert!(!fixture.view.read(cx).is_acting()));
}

#[gpui_kit::test]
fn a_double_click_switches_too(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.double_click("ref:gh-pages", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(current(&fixture.demo), "gh-pages");
}

#[gpui_kit::test]
fn one_click_only_shows_the_branch(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    fixture.click(cx, "ref:gh-pages");
    assert_eq!(current(&fixture.demo), "main");
    assert_eq!(fixture.selected_summary(cx), "Publish docs");
}

#[gpui_kit::test]
fn a_refused_switch_says_which_files_are_in_the_way(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    std::fs::write(fixture.demo.join("README.md"), "mine\n").unwrap();
    fixture.choose(cx, "ref:gh-pages", "Checkout");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Cannot checkout gh-pages"));
    let files = fixture.label(cx, ("notification-files", 0usize));
    assert_eq!(files.as_deref(), Some("README.md"));
    assert_eq!(fixture.label(cx, ("notification-message", 0usize)), None);
    fixture.click(cx, ("notification-details", 0usize));
    let message = fixture.label(cx, ("notification-message", 0usize)).unwrap();
    assert!(message.contains("README.md"), "{message}");
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, ("notification", 0usize)), None);
    assert_eq!(current(&fixture.demo), "main");
    let kept = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(kept, "mine\n");
}

#[gpui_kit::test]
fn a_branch_is_created_on_a_commit(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let row = cx.update(|cx| {
        let commits = &fixture.view.read(cx).snapshot().unwrap().commits;
        commits
            .iter()
            .position(|c| c.summary == "Add config")
            .unwrap()
    });
    fixture.choose(cx, ("commit-row", row), "Create a Branch Here…");
    fixture.type_name(cx, "fix/config");
    fixture.click(cx, "branch-switch");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(current(&fixture.demo), "main");
    let summary = git(&fixture.demo, &["log", "-1", "--format=%s", "fix/config"]);
    assert_eq!(summary, "Add config");

    fixture.choose(cx, "ref:gh-pages", "Create a Branch Here…");
    fixture.type_name(cx, "pages-2");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "pages-2");
    assert_eq!(fixture.label(cx, "prompt"), None);
}

#[gpui_kit::test]
fn a_name_that_cannot_be_used_is_refused_before_git_runs(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let before = branches(&fixture.demo);
    fixture.choose(cx, "ref:gh-pages", "Create a Branch Here…");
    assert_eq!(fixture.label(cx, "branch-name-error"), None);
    for (name, error) in [
        ("two words", "Git does not accept this name."),
        ("main", "There is already a branch named main."),
    ] {
        fixture.type_name(cx, name);
        let shown = fixture.label(cx, "branch-name-error");
        assert_eq!(shown.as_deref(), Some(error));
        fixture.press(cx, "enter");
        assert!(fixture.label(cx, "prompt").is_some());
    }
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(branches(&fixture.demo), before);
}

#[gpui_kit::test]
fn a_branch_is_renamed(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    fixture.choose(cx, "ref:gh-pages", "Rename…");
    fixture.type_name(cx, "pages");
    fixture.press(cx, "enter");
    let left = branches(&fixture.demo);
    assert!(left.contains(&"pages".into()) && !left.contains(&"gh-pages".into()));
    assert!(fixture.label(cx, "ref:pages").is_some());
}

#[gpui_kit::test]
fn a_deletion_is_confirmed_and_says_what_only_the_branch_has(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    git(&fixture.demo, &["branch", "merged", "main~1"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    fixture.choose(cx, "ref:merged", "Delete…");
    fixture.click(cx, "prompt-cancel");
    assert!(branches(&fixture.demo).contains(&"merged".into()));
    fixture.choose(cx, "ref:merged", "Delete…");
    assert_eq!(fixture.label(cx, "prompt-warning"), None);
    assert_eq!(
        fixture.label(cx, "prompt-confirm").as_deref(),
        Some("Delete")
    );
    fixture.click(cx, "prompt-confirm");
    assert!(!branches(&fixture.demo).contains(&"merged".into()));

    fixture.choose(cx, "ref:gh-pages", "Delete…");
    let list = fixture.label(cx, "prompt-list").unwrap();
    let count = git(&fixture.demo, &["rev-list", "--count", "gh-pages"]);
    assert_eq!(list.lines().count().to_string(), count);
    let button = fixture.label(cx, "prompt-confirm");
    assert_eq!(button.as_deref(), Some("Delete Anyway"));
    fixture.press(cx, "enter");
    assert!(!branches(&fixture.demo).contains(&"gh-pages".into()));
}

#[gpui_kit::test]
fn the_current_branch_is_neither_switched_to_nor_deleted(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    fixture.choose(cx, "ref:main", "Delete…");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert!(branches(&fixture.demo).contains(&"main".into()));
}

#[gpui_kit::test]
fn a_remote_branch_gives_its_local_branch(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let switch = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            fixture.view.update(cx, |view, cx| {
                let refs = &view.snapshot().unwrap().refs;
                let remote = refs.iter().find(|r| r.name == "origin/feature/export");
                let remote = remote.unwrap().clone();
                view.switch_to(&remote, cx);
            })
        });
        cx.run_until_parked();
    };
    // The local branch that has its name is used as it is.
    let local = git(&fixture.demo, &["rev-parse", "feature/export"]);
    switch(cx);
    assert_eq!(current(&fixture.demo), "feature/export");
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), local);

    git(&fixture.demo, &["switch", "-q", "main"]);
    git(&fixture.demo, &["branch", "-D", "feature/export"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    switch(cx);
    assert_eq!(current(&fixture.demo), "feature/export");
    let remote = git(&fixture.demo, &["rev-parse", "origin/feature/export"]);
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), remote);
}

#[gpui_kit::test]
fn the_menu_fetches_from_the_remotes(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let parent = fixture.demo.parent().unwrap();
    let (origin, other) = (parent.join("origin.git"), parent.join("other"));
    git(
        parent,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &["commit", "-q", "--allow-empty", "-m", "From elsewhere"],
    );
    git(&other, &["push", "-q", "origin", "HEAD"]);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Fetch All Remotes");
    cx.update(|cx| {
        let view = fixture.view.read(cx);
        assert!(!view.is_on_network() && !view.is_acting());
        let commits = &view.snapshot().unwrap().commits;
        assert!(commits.iter().any(|c| c.summary == "From elsewhere"));
    });
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(current(&fixture.demo), "main");
}

#[gpui_kit::test]
fn a_fetch_that_fails_shows_what_git_says(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    git(
        &fixture.demo,
        &["remote", "set-url", "origin", "/gone/origin.git"],
    );
    choose_in_menu(cx, fixture.handle, "pull-menu", "Fetch All Remotes");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The fetch failed"));
    let message = fixture.label(cx, ("notification-message", 0usize)).unwrap();
    assert!(message.contains("/gone/origin.git"), "{message}");
}

#[gpui_kit::test]
fn without_git_the_message_leads_to_settings(cx: &mut TestAppContext) {
    let fixture = open(cx, false);
    fixture.choose(cx, "ref:gh-pages", "Checkout");
    assert!(fixture.label(cx, ("notification-text", 0usize)).is_some());
    fixture.click(cx, ("notification-settings", 0usize));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert_eq!(current(&fixture.demo), "main");
}

impl Fixture {
    fn row_of(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let commits = &self.view.read(cx).snapshot().unwrap().commits;
            commits.iter().position(|c| c.summary == summary).unwrap()
        })
    }

    fn double_click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.double_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_double_click_on_a_graph_label_switches(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let row = fixture.row_of(cx, "Publish docs");
    fixture.double_click(cx, ("ref-label", row));
    assert_eq!(current(&fixture.demo), "gh-pages");
    cx.update(|cx| assert!(!fixture.view.read(cx).is_acting()));
}

/// Double-clicks the remote label of feature/export, whose local branch is on another commit.
fn open_remote_export(fixture: &Fixture, cx: &mut TestAppContext) {
    let row = fixture.row_of(cx, "Tweak export on remote");
    fixture.double_click(cx, ("ref-label", row));
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("feature/export already exists here"));
    assert_eq!(current(&fixture.demo), "main");
}

fn tip(fixture: &Fixture, rev: &str) -> String {
    git(&fixture.demo, &["rev-parse", rev])
}

#[gpui_kit::test]
fn the_current_branch_is_put_back_on_its_remote_one(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let (made, there) = (tip(&fixture, "main"), tip(&fixture, "origin/main"));
    let row = fixture.row_of(cx, "Merge topics a, b and c");
    fixture.double_click(cx, ("ref-label", row));
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("origin/main is on "), "{text}");
    assert_eq!(fixture.label(cx, "twin-checkout"), None);
    fixture.click(cx, "twin-reset");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title, Some(format!("Put main back on {}?", &there[..7])));
    let warning = fixture.label(cx, "prompt-warning").unwrap();
    assert!(warning.contains("never pushed"), "{warning}");
    assert_eq!(tip(&fixture, "main"), made);
    fixture.click(cx, "prompt-confirm");
    assert_eq!(tip(&fixture, "main"), there);
}

#[gpui_kit::test]
fn the_panel_asks_too_and_a_branch_is_created_on_the_remote_one(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let (local, there) = (tip(&fixture, "main"), tip(&fixture, "origin/main"));
    fixture.click(cx, "folder:Remote:origin");
    fixture.double_click(cx, "ref:origin/main");
    // Without a name, Enter does nothing.
    fixture.press(cx, "enter");
    assert!(fixture.label(cx, "prompt").is_some());
    fixture.type_name(cx, "from-remote");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "from-remote");
    assert_eq!(tip(&fixture, "HEAD"), there);
    assert_eq!(tip(&fixture, "main"), local);
}

#[gpui_kit::test]
fn a_local_branch_that_differs_is_still_checked_out_as_it_is(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let local = tip(&fixture, "feature/export");
    open_remote_export(&fixture, cx);
    fixture.click(cx, "twin-checkout");
    assert_eq!(current(&fixture.demo), "feature/export");
    assert_eq!(tip(&fixture, "HEAD"), local);
}

/// Gives feature/export a commit that its remote branch lacks.
fn part_export(fixture: &Fixture, cx: &mut TestAppContext) {
    let tree = tip(fixture, "feature/export^{tree}");
    let made = ["commit-tree", &tree, "-p", "feature/export", "-m", "Mine"];
    let made = git(&fixture.demo, &made);
    git(&fixture.demo, &["branch", "-f", "feature/export", &made]);
    fixture.reload(cx);
}

#[gpui_kit::test]
fn another_branch_is_checked_out_before_its_reset(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    part_export(&fixture, cx);
    let main = tip(&fixture, "main");
    open_remote_export(&fixture, cx);
    assert_eq!(fixture.label(cx, "twin-advance"), None);
    fixture.click(cx, "twin-reset");
    assert_eq!(current(&fixture.demo), "feature/export");
    let title = fixture.label(cx, "prompt-title").unwrap();
    assert!(title.starts_with("Put feature/export back on "), "{title}");
    fixture.click(cx, "prompt-confirm");
    let there = tip(&fixture, "origin/feature/export");
    assert_eq!(tip(&fixture, "feature/export"), there);
    assert_eq!(tip(&fixture, "main"), main);
}

#[gpui_kit::test]
fn a_late_branch_is_checked_out_and_moved_forward(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    open_remote_export(&fixture, cx);
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.contains("has 1 commit that your"), "{text}");
    assert_eq!(fixture.label(cx, "twin-reset"), None);
    fixture.click(cx, "twin-advance");
    assert_eq!(current(&fixture.demo), "feature/export");
    let there = tip(&fixture, "origin/feature/export");
    assert_eq!(tip(&fixture, "HEAD"), there);
}

#[gpui_kit::test]
fn enter_moves_the_current_branch_forward_and_keeps_the_changes(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let there = tip(&fixture, "origin/main");
    git(&fixture.demo, &["stash", "-q", "--include-untracked"]);
    git(&fixture.demo, &["reset", "-q", "--hard", "origin/main~1"]);
    std::fs::write(fixture.demo.join("mine.txt"), "mine\n").unwrap();
    git(&fixture.demo, &["add", "mine.txt"]);
    fixture.reload(cx);
    let row = fixture.row_of(cx, "Merge topics a, b and c");
    fixture.double_click(cx, ("ref-label", row));
    assert_eq!(fixture.label(cx, "twin-checkout"), None);
    fixture.press(cx, "enter");
    assert_eq!(tip(&fixture, "main"), there);
    let staged = git(&fixture.demo, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, "mine.txt");
}

#[gpui_kit::test]
fn a_name_still_creates_a_branch_on_a_late_one(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let local = tip(&fixture, "feature/export");
    open_remote_export(&fixture, cx);
    fixture.type_name(cx, "from-remote");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "from-remote");
    assert_eq!(tip(&fixture, "feature/export"), local);
}

#[gpui_kit::test]
fn a_refused_checkout_moves_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let local = tip(&fixture, "feature/export");
    std::fs::write(fixture.demo.join("NOTES.md"), "mine\n").unwrap();
    open_remote_export(&fixture, cx);
    fixture.click(cx, "twin-advance");
    assert_eq!(current(&fixture.demo), "main");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(tip(&fixture, "feature/export"), local);
}

#[gpui_kit::test]
fn nothing_moves_during_a_merge(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    git(
        &fixture.demo,
        &["merge", "--no-commit", "--no-ff", "feature/export"],
    );
    fixture.reload(cx);
    open_remote_export(&fixture, cx);
    fixture.click(cx, "twin-advance");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("feature/export already exists here"));
}

#[gpui_kit::test]
fn a_local_branch_on_the_same_commit_is_checked_out_at_once(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    git(
        &fixture.demo,
        &["branch", "-qf", "feature/export", "origin/feature/export"],
    );
    fixture.reload(cx);
    fixture.click(cx, "folder:Remote:origin");
    fixture.click(cx, "folder:Remote:origin/feature");
    fixture.double_click(cx, "ref:origin/feature/export");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(current(&fixture.demo), "feature/export");
}

#[gpui_kit::test]
fn a_double_click_on_a_remote_only_label_tracks_it(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    git(&fixture.demo, &["branch", "-qD", "feature/export"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    let row = fixture.row_of(cx, "Tweak export on remote");
    fixture.double_click(cx, ("ref-label", row));
    assert_eq!(current(&fixture.demo), "feature/export");
    let upstream = git(&fixture.demo, &["rev-parse", "--abbrev-ref", "@{u}"]);
    assert_eq!(upstream, "origin/feature/export");
}

#[gpui_kit::test]
fn one_click_on_a_graph_label_does_not_switch(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let row = fixture.row_of(cx, "Publish docs");
    fixture.click(cx, ("ref-label", row));
    assert_eq!(current(&fixture.demo), "main");
}

#[gpui_kit::test]
fn a_double_click_on_a_tag_label_does_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let row = fixture.row_of(cx, "Rename config");
    assert_eq!(
        fixture.label(cx, ("ref-label", row)).as_deref(),
        Some("v1.0")
    );
    fixture.double_click(cx, ("ref-label", row));
    assert_eq!(current(&fixture.demo), "main");
    assert_eq!(fixture.label(cx, "prompt"), None);
}

fn on_origin(demo: &Path, branch: &str) -> String {
    let origin = demo.parent().unwrap().join("origin.git");
    git(&origin, &["log", "-1", "--format=%s", branch])
}

#[gpui_kit::test]
fn a_branch_is_pushed_without_a_checkout(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let follow = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(&fixture.demo, &follow);
    git(&fixture.demo, &["switch", "-q", "gh-pages"]);
    git(&fixture.demo, &["push", "-q", "-u", "origin", "gh-pages"]);
    fixture.reload(cx);
    fixture.choose(cx, "ref:main", "Push ↑1");
    assert_eq!(on_origin(&fixture.demo, "main"), "Local work not pushed");
    assert_eq!(current(&fixture.demo), "gh-pages");
    let text = fixture.label(cx, ("notification-text", 0usize));
    assert_eq!(text.as_deref(), Some("1 commit sent to origin/main."));
}

#[gpui_kit::test]
fn a_refused_push_of_another_branch_is_about_that_one(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let follow = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(demo, &follow);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    let commit = ["commit", "-q", "--allow-empty", "-m", "Elsewhere"];
    git(&other, &commit);
    git(&other, &["push", "-q", "origin", "main"]);
    git(demo, &["switch", "-q", "gh-pages"]);
    git(demo, &["push", "-q", "-u", "origin", "gh-pages"]);
    fixture.reload(cx);
    fixture.choose(cx, "ref:main", "Push ↑1");
    // The Pull button is for the current branch.
    assert_eq!(fixture.label(cx, ("notification-pull", 0usize)), None);
    fixture.click(cx, ("notification-force-push", 0usize));
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Force push main to origin/main?"));
}

#[gpui_kit::test]
fn a_branch_is_pushed_under_the_name_typed(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let origin = demo.parent().unwrap().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(demo, &["remote", "add", "upstream", origin]);
    git(demo, &["fetch", "-q", "upstream"]);
    fixture.reload(cx);
    fixture.choose(cx, "ref:main", "Push to…");
    let outlook = |cx: &mut TestAppContext| fixture.label(cx, "push-outlook").unwrap();
    assert_eq!(outlook(cx), "Sends 1 commit to origin/main.");
    for (name, said) in [
        ("two words", "Git does not accept this name."),
        (
            "feature/export",
            "origin/feature/export has 3 commits that main does not. It would take a force push.",
        ),
    ] {
        fixture.type_name(cx, name);
        assert_eq!(outlook(cx), said);
        fixture.press(cx, "enter");
        assert!(fixture.label(cx, "prompt").is_some());
    }
    fixture.type_name(cx, "trial");
    assert_eq!(outlook(cx), "Creates origin/trial.");
    fixture.click(cx, ("push-remote", 1usize));
    assert_eq!(outlook(cx), "Creates upstream/trial.");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(on_origin(demo, "trial"), "Local work not pushed");
    let followed = ["rev-parse", "--abbrev-ref", "main@{upstream}"];
    assert_eq!(git(demo, &followed), "upstream/trial");

    // Following it was an answer: there is nothing more to ask.
    git(demo, &["commit", "-q", "--allow-empty", "-m", "Next"]);
    fixture.reload(cx);
    fixture.click(cx, "push");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(on_origin(demo, "trial"), "Next");
}

#[gpui_kit::test]
fn a_branch_pushed_elsewhere_once_follows_what_it_did(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let follow = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(demo, &follow);
    fixture.reload(cx);
    fixture.choose(cx, "ref:main", "Push to…");
    fixture.type_name(cx, "copy");
    fixture.click(cx, ("push-follow", 0usize));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(on_origin(demo, "copy"), "Local work not pushed");
    let followed = ["rev-parse", "--abbrev-ref", "main@{upstream}"];
    assert_eq!(git(demo, &followed), "origin/main");
}

#[gpui_kit::test]
fn the_followed_branch_is_chosen_in_a_list(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let followed = [
        "for-each-ref",
        "--format=%(upstream:short)",
        "refs/heads/main",
    ];
    let before = git(demo, &followed);
    assert_eq!(before, "");
    let row = |cx: &mut TestAppContext, name: &str| {
        (0..20usize).find(|i| {
            let label = fixture.label(cx, ("upstream", *i));
            label.is_some_and(|label| label.split(", ").next() == Some(name))
        })
    };

    fixture.choose(cx, "ref:main", "Followed Branch…");
    // It follows nothing yet.
    assert_eq!(fixture.label(cx, "upstream-none"), None);
    let main = row(cx, "origin/main").unwrap();
    let label = fixture.label(cx, ("upstream", main));
    assert_eq!(label.as_deref(), Some("origin/main, same name"));
    fixture.press(cx, "enter");
    assert!(fixture.label(cx, "prompt").is_some());
    fixture.type_name(cx, "EXPORT");
    assert_eq!(row(cx, "origin/main"), None);
    let export = row(cx, "origin/feature/export").unwrap();
    fixture.click(cx, ("upstream", export));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(git(demo, &followed), "origin/feature/export");
    let text = fixture.label(cx, ("notification-text", 0usize));
    assert_eq!(text.as_deref(), Some("main follows origin/feature/export."));

    let entry = "Followed Branch: origin/feature/export…";
    fixture.choose(cx, "ref:main", entry);
    fixture.click(cx, "upstream-none");
    fixture.press(cx, "enter");
    assert_eq!(git(demo, &followed), "");
}

#[gpui_kit::test]
fn a_branch_that_is_gone_can_stop_being_followed(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let follow = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(demo, &follow);
    git(demo, &["update-ref", "-d", "refs/remotes/origin/main"]);
    fixture.reload(cx);
    fixture.choose(cx, "ref:main", "Followed Branch: origin/main…");
    fixture.click(cx, "upstream-none");
    fixture.click(cx, "prompt-confirm");
    let followed = ["for-each-ref", "--format=%(upstream)", "refs/heads/main"];
    assert_eq!(git(demo, &followed), "");
}

impl Fixture {
    /// Shows the branches of this name in the panel, their folders open.
    fn filter(&self, cx: &mut TestAppContext, name: &str) {
        self.press(cx, "secondary-alt-f");
        self.type_name(cx, name);
    }
}

fn has_branch(root: &Path, name: &str) -> bool {
    let full = format!("refs/heads/{name}");
    !git(root, &["for-each-ref", &full]).is_empty()
}

#[gpui_kit::test]
fn a_branch_is_deleted_on_its_remote_then_comes_back(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let origin = demo.parent().unwrap().join("origin.git");
    let was = git(&origin, &["rev-parse", "feature/export"]);
    fixture.filter(cx, "export");
    fixture.choose(cx, "ref:origin/feature/export", "Delete on origin…");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Delete feature/export on origin?"));
    assert!(fixture.label(cx, "prompt-warning").is_some());
    let lost = fixture.label(cx, "prompt-list").unwrap();
    assert!(lost.contains("Tweak export on remote"), "{lost}");
    fixture.click(cx, "prompt-confirm");
    assert!(!has_branch(&origin, "feature/export"));
    assert!(has_branch(demo, "feature/export"));
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Branch deleted on origin"));

    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(git(&origin, &["rev-parse", "feature/export"]), was);
    let title = fixture.label(cx, ("notification-title", 1usize));
    assert_eq!(title.as_deref(), Some("Branch back on origin"));
}

#[gpui_kit::test]
fn a_branch_is_deleted_on_both_sides_and_undone_at_once(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let origin = demo.parent().unwrap().join("origin.git");
    let was = git(demo, &["rev-parse", "feature/export"]);
    git(
        demo,
        &[
            "branch",
            "-q",
            "-u",
            "origin/feature/export",
            "feature/export",
        ],
    );
    fixture.reload(cx);
    fixture.filter(cx, "export");
    fixture.choose(cx, "ref:feature/export", "Delete…");
    let other = fixture.label(cx, "prompt-other");
    assert_eq!(other.as_deref(), Some("Delete Here and on origin"));
    let here = fixture.label(cx, "prompt-confirm");
    assert_eq!(here.as_deref(), Some("Delete Here"));
    let warning = fixture.label(cx, "prompt-warning").unwrap();
    assert!(warning.starts_with("“Delete Here and on origin” loses "));
    fixture.click(cx, "prompt-other");
    assert!(!has_branch(&origin, "feature/export"));
    assert!(!has_branch(demo, "feature/export"));
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Branch deleted here and on origin"));

    fixture.click(cx, ("notification-undo", 0usize));
    assert!(has_branch(&origin, "feature/export"));
    assert_eq!(git(demo, &["rev-parse", "feature/export"]), was);
    let followed = ["rev-parse", "--abbrev-ref", "feature/export@{upstream}"];
    assert_eq!(git(demo, &followed), "origin/feature/export");
}

#[gpui_kit::test]
fn a_remote_branch_that_moved_stays_and_so_does_the_local_one(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    let origin = demo.parent().unwrap().join("origin.git");
    git(
        &origin,
        &["update-ref", "refs/heads/feature/export", "main"],
    );
    git(
        demo,
        &[
            "branch",
            "-q",
            "-u",
            "origin/feature/export",
            "feature/export",
        ],
    );
    fixture.reload(cx);
    fixture.filter(cx, "export");
    fixture.choose(cx, "ref:feature/export", "Delete…");
    fixture.click(cx, "prompt-other");
    assert!(has_branch(&origin, "feature/export"));
    assert!(has_branch(demo, "feature/export"));
    let text = fixture.label(cx, ("notification-text", 0usize)).unwrap();
    assert!(
        text.starts_with("It has commits never seen here."),
        "{text}"
    );
    fixture.click(cx, ("notification-fetch", 0usize));
    let seen = git(demo, &["rev-parse", "origin/feature/export"]);
    assert_eq!(seen, git(&origin, &["rev-parse", "main"]));
}

#[gpui_kit::test]
fn a_started_branch_never_takes_the_one_it_came_from(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    git(demo, &["branch", "-q", "--track", "started", "origin/main"]);
    fixture.reload(cx);
    fixture.choose(cx, "ref:started", "Delete…");
    assert_eq!(fixture.label(cx, "prompt-other"), None);
}

#[gpui_kit::test]
fn the_default_branch_of_a_remote_is_not_deleted(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let demo = &fixture.demo;
    git(demo, &["remote", "set-head", "origin", "main"]);
    fixture.reload(cx);
    fixture.filter(cx, "main");
    fixture.choose(cx, "ref:origin/main", "Delete on origin…");
    assert_eq!(fixture.label(cx, "prompt"), None);
}

#[gpui_kit::test]
fn a_commit_gives_the_menu_of_its_branches(cx: &mut TestAppContext) {
    let fixture = open(cx, true);
    let row = fixture.row_of(cx, "Tweak export on remote");
    fixture.choose(cx, ("commit-message", row), "origin/feature/export");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let entry = window.find_by_label("Delete on origin…").bounds().center();
        window.pointer_move(entry, None, cx);
        window.pointer_down(entry, MouseButton::Left, cx);
        window.pointer_up(entry, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Delete feature/export on origin?"));
}
