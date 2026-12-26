//! What is said of the hooks that git runs during an action.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{choose_in_menu, git, make_demo, open_repo, resize, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Opens a repository with this hook and a staged file.
fn open(cx: &mut TestAppContext, hook: &str, script: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    for (key, value) in [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(&demo, &["config", key, value]);
    }
    fluxio_testkit::write_script(&demo.join(".git/hooks").join(hook), script);
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    git(&demo, &["add", "README.md"]);
    let reader = Arc::new(GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    cx.update(with_git);
    cx.update(fluxio_app::git_choice::search_again);
    resize(cx, handle, 1200., 900.);
    cx.update(|cx| view.update(cx, |view, cx| view.select_working(cx)));
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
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

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    /// Starts a commit without waiting for its end.
    fn commit(&self, cx: &mut TestAppContext) {
        let message = "Work".into();
        let action = fluxio_git::actions::GitAction::Commit { message };
        cx.update(|cx| self.view.update(cx, |view, cx| view.run_action(action, cx)));
    }

    fn head(&self) -> String {
        git(&self.demo, &["log", "-1", "--format=%s"])
    }

    fn title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, ("notification-title", 0usize))
    }
}

#[gpui_kit::test]
fn a_hook_that_refuses_is_named_and_all_it_says_can_be_read(cx: &mut TestAppContext) {
    let script = "for n in 1 2 3 4 5 6 7 8; do echo \"line $n\"; done; exit 3";
    let fixture = open(cx, "pre-commit", script);
    fixture.commit(cx);
    cx.run_until_parked();
    let title = fixture.title(cx);
    assert_eq!(title.as_deref(), Some("pre-commit refused the commit"));
    let said = fixture.label(cx, ("notification-message", 0usize)).unwrap();
    assert!(said.starts_with("line 3\n") && said.ends_with("line 8"));
    fixture.click(cx, ("notification-hook-output", 0usize));
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title.as_deref(), Some("Output of pre-commit"));
    let said = fixture.label(cx, "hook-output").unwrap();
    assert!(said.starts_with("line 1\n"), "{said}");
    fixture.click(cx, "hook-output-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(said));
    fixture.click(cx, "prompt-cancel");
    assert_eq!(fixture.label(cx, "hook-output"), None);
}

#[gpui_kit::test]
fn a_hook_without_its_program_is_explained(cx: &mut TestAppContext) {
    let fixture = open(cx, "pre-commit", "nosuchprogram");
    fixture.commit(cx);
    cx.run_until_parked();
    let text = fixture.label(cx, ("notification-text", 0usize)).unwrap();
    assert!(text.starts_with("A program that this hook calls cannot be found."));
}

#[gpui_kit::test]
fn a_hook_that_fails_after_the_commit_is_told_after_it(cx: &mut TestAppContext) {
    let fixture = open(cx, "post-commit", "echo no tags; exit 1");
    fixture.commit(cx);
    cx.run_until_parked();
    assert_eq!(fixture.title(cx).as_deref(), Some("Commit done"));
    let title = fixture.label(cx, ("notification-title", 1usize));
    assert_eq!(
        title.as_deref(),
        Some("Commit done, but post-commit failed")
    );
    let said = fixture.label(cx, ("notification-message", 1usize));
    assert_eq!(said.as_deref(), Some("no tags"));
    assert_eq!(fixture.head(), "Work");
}

#[gpui_kit::test]
fn a_slow_hook_is_shown_and_can_be_stopped(cx: &mut TestAppContext) {
    let fixture = open(cx, "pre-commit", "echo checking; sleep 20");
    fixture.commit(cx);
    let mut steps = 0;
    while fixture.label(cx, "hook-running").is_none() {
        assert!(cx.executor().tick() && steps < 10_000, "no hook on screen");
        steps += 1;
    }
    let title = fixture.label(cx, "hook-title");
    assert_eq!(title.as_deref(), Some("pre-commit is running, 1 s"));
    let lines = fixture.label(cx, "hook-lines");
    assert_eq!(lines.as_deref(), Some("checking"));
    fixture.click(cx, "hook-stop");
    assert_eq!(fixture.label(cx, "hook-running"), None);
    assert_eq!(fixture.title(cx).as_deref(), Some("Commit stopped"));
    assert_ne!(fixture.head(), "Work");
}

#[gpui_kit::test]
fn a_refused_commit_can_be_made_all_the_same(cx: &mut TestAppContext) {
    let fixture = open(cx, "pre-commit", "echo no; exit 1");
    fixture.commit(cx);
    cx.run_until_parked();
    assert_ne!(fixture.head(), "Work");
    let id = ("notification-without-hooks", 0usize);
    assert_eq!(fixture.label(cx, id).as_deref(), Some("Commit Anyway"));
    fixture.click(cx, id);
    assert_eq!(fixture.head(), "Work");
    assert_eq!(fixture.label(cx, ("notification-title", 0usize)), None);
}

#[gpui_kit::test]
fn the_menu_commits_without_hooks_when_there_are_some(cx: &mut TestAppContext) {
    let fixture = open(cx, "pre-commit", "exit 1");
    fixture.click(cx, "commit-title");
    cx.update_window(fixture.handle, |_, window, cx| window.input("Typed", cx))
        .unwrap();
    cx.run_until_parked();
    choose_in_menu(cx, fixture.handle, "commit-menu", "Commit without Hooks");
    assert_eq!(fixture.head(), "Typed");
}

#[gpui_kit::test]
fn the_push_menu_passes_over_a_hook_only_when_there_is_one(cx: &mut TestAppContext) {
    let fixture = open(cx, "pre-push", "exit 1");
    choose_in_menu(cx, fixture.handle, "push-menu", "Push without Hooks");
    assert_eq!(fixture.title(cx).as_deref(), Some("Push done"));
}
