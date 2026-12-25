//! The window that shows the hooks of a repository.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{choose_in_menu, git, make_demo, open_repo, resize};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::actions::{CloseOverlay, ShowHooks};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

const CHECK: &str = "#!/bin/sh\ncargo fmt --check\n";

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext, hooks: &[(&str, &str)]) -> Fixture {
    open_with(cx, hooks, |_| {})
}

/// `prepare` changes the repository before it is opened.
fn open_with(
    cx: &mut TestAppContext,
    hooks: &[(&str, &str)],
    prepare: impl FnOnce(&Path),
) -> Fixture {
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
    for (name, script) in hooks {
        let file = demo.join(".git/hooks").join(name);
        fluxio_git::hooks::save(&file, script).unwrap();
    }
    prepare(&demo);
    let reader = Arc::new(GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    let program = GitProgram {
        path: "git".into(),
        version: "2.40.1".into(),
    };
    let programs = GitPrograms {
        programs: vec![program],
        ..Default::default()
    };
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| programs.clone()),
            check: Arc::new(|_| None),
        })
    });
    cx.update(fluxio_app::git_choice::search_again);
    resize(cx, handle, 1200., 900.);
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    fn show(&self, cx: &mut TestAppContext) {
        self.act(cx, Box::new(ShowHooks));
    }

    fn act(&self, cx: &mut TestAppContext, action: Box<dyn gpui_kit::Action>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_action(action, cx);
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

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        self.click(cx, "hook-script");
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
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

    fn row(&self, cx: &mut TestAppContext, index: usize) -> Option<String> {
        self.label(cx, ("hook-row", index))
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.demo.join(".git/hooks").join(name)).ok()
    }
}

#[gpui_kit::test]
fn the_hooks_are_listed_by_moment_with_the_script_of_the_first(cx: &mut TestAppContext) {
    let lfs = "#!/bin/sh\ngit lfs pre-push \"$@\"\n";
    let hooks = [
        ("commit-msg.disabled", "#!/bin/sh\n"),
        ("pre-commit", CHECK),
        ("pre-push", lfs),
    ];
    let fixture = open(cx, &hooks);
    fixture.show(cx);
    let title = fixture.label(cx, "hooks-title").unwrap();
    assert!(title.starts_with("Git hooks of "), "{title}");
    let place = fixture.label(cx, "hooks-place");
    assert_eq!(
        place.as_deref(),
        Some("Folder .git/hooks, on this computer only")
    );
    let rows = [0, 1, 2].map(|i| fixture.row(cx, i).unwrap());
    assert_eq!(rows[0], "Before a commit, pre-commit, On");
    assert_eq!(rows[1], "Check the message, commit-msg, Off");
    assert_eq!(rows[2], "Git LFS, 1 hook, ");
    assert_eq!(fixture.label(cx, "hook-script").as_deref(), Some(CHECK));
    fixture.click(cx, ("hook-row", 2usize));
    let title = fixture.label(cx, "hook-moment");
    assert_eq!(title.as_deref(), Some("Set by Git LFS"));
    assert_eq!(fixture.label(cx, "hook-remove"), None);
}

#[gpui_kit::test]
fn a_hook_is_turned_off_and_on(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("pre-commit", CHECK)]);
    fixture.show(cx);
    fixture.click(cx, "hook-on");
    assert_eq!(fixture.read("pre-commit"), None);
    assert_eq!(fixture.label(cx, "hook-on").as_deref(), Some("off"));
    assert_eq!(fixture.label(cx, "hook-script").as_deref(), Some(CHECK));
    fixture.click(cx, "hook-on");
    assert_eq!(fixture.read("pre-commit").as_deref(), Some(CHECK));
}

#[gpui_kit::test]
fn a_script_is_changed_and_saved(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("pre-commit", CHECK)]);
    fixture.show(cx);
    assert_eq!(fixture.label(cx, "hook-save"), None);
    fixture.type_text(cx, "echo hi\n");
    fixture.click(cx, "hook-save");
    let script = fixture.read("pre-commit").unwrap();
    assert!(script.contains("echo hi") && script.contains("cargo fmt"));
    assert_eq!(fixture.label(cx, "hook-save"), None);
    assert_eq!(fixture.label(cx, "hook-script"), Some(script));
}

#[gpui_kit::test]
fn what_is_not_saved_is_not_lost_by_closing(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("pre-commit", CHECK), ("pre-push", CHECK)]);
    fixture.show(cx);
    fixture.type_text(cx, "echo hi\n");
    // Another one may be read meanwhile.
    fixture.click(cx, ("hook-row", 1usize));
    fixture.click(cx, ("hook-row", 0usize));
    let script = fixture.label(cx, "hook-script").unwrap();
    assert!(script.contains("echo hi"));
    fixture.click(cx, "hooks-close");
    assert!(fixture.label(cx, "hooks-leaving").is_some());
    fixture.click(cx, "hooks-stay");
    assert!(fixture.label(cx, "hooks-window").is_some());
    fixture.click(cx, "hooks-close");
    fixture.click(cx, "hooks-leave");
    assert_eq!(fixture.label(cx, "hooks-window"), None);
    assert_eq!(fixture.read("pre-commit").as_deref(), Some(CHECK));
}

#[gpui_kit::test]
fn a_deleted_hook_comes_back(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("pre-commit", CHECK)]);
    fixture.show(cx);
    fixture.click(cx, "hook-remove");
    assert_eq!(fixture.read("pre-commit"), None);
    assert!(fixture.label(cx, "hooks-none").is_some());
    let said = fixture.label(cx, "hook-removed");
    assert_eq!(said.as_deref(), Some("pre-commit deleted"));
    fixture.click(cx, "hook-put-back");
    assert_eq!(fixture.read("pre-commit").as_deref(), Some(CHECK));
    assert_eq!(fixture.label(cx, "hook-script").as_deref(), Some(CHECK));
    fixture.act(cx, Box::new(CloseOverlay));
    assert_eq!(fixture.label(cx, "hooks-window"), None);
}

#[gpui_kit::test]
fn a_shared_hook_is_changed_but_never_cut(cx: &mut TestAppContext) {
    let fixture = open(cx, &[]);
    git(&fixture.demo, &["config", "core.hooksPath", ".githooks"]);
    let file = fixture.demo.join(".githooks/pre-commit");
    fluxio_git::hooks::save(&file, CHECK).unwrap();
    fixture.show(cx);
    let place = fixture.label(cx, "hooks-place");
    assert_eq!(
        place.as_deref(),
        Some("Folder .githooks, in the repository")
    );
    let buttons = ["hook-on", "hook-remove"].map(|id| fixture.label(cx, id));
    assert_eq!(buttons, [None, None]);
    fixture.type_text(cx, "echo hi\n");
    fixture.click(cx, "hook-save");
    let script = std::fs::read_to_string(file).unwrap();
    assert!(script.contains("echo hi"));
}

#[gpui_kit::test]
fn the_window_says_how_a_hook_last_ended(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("post-commit", "#!/bin/sh\nnosuchprogram\n")]);
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    git(&fixture.demo, &["add", "README.md"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.select_working(cx)));
    cx.run_until_parked();
    choose_in_menu(cx, fixture.handle, "commit-menu", "Git Hooks…");
    let last = fixture.label(cx, "hook-last").unwrap();
    assert!(last.starts_with("Has not run"), "{last}");
    fixture.click(cx, "hooks-close");
    let message = "Work".into();
    let action = fluxio_git::actions::GitAction::Commit { message };
    cx.update(|cx| {
        fixture
            .view
            .update(cx, |view, cx| view.run_action(action, cx))
    });
    cx.run_until_parked();
    fixture.click(cx, ("notification-hook-file", 1usize));
    let last = fixture.label(cx, "hook-last").unwrap();
    assert!(last.starts_with("Last run: just now, failed in "), "{last}");
}

#[gpui_kit::test]
fn a_hook_is_added_from_a_template(cx: &mut TestAppContext) {
    let lfs = "#!/bin/sh\ngit lfs pre-push \"$@\"\n";
    let fixture = open(cx, &[("pre-commit", CHECK), ("pre-push", lfs)]);
    fixture.show(cx);
    fixture.click(cx, "hook-add");
    // The first moment without a hook.
    let script = fixture.label(cx, "hook-script").unwrap();
    assert!(script.contains("types="), "{script}");
    fixture.click(cx, ("hook-moment-choice", 0usize));
    let note = fixture.label(cx, "hook-room").unwrap();
    assert!(note.starts_with("A hook is already there."), "{note}");
    fixture.click(cx, ("hook-template", 1usize));
    let script = fixture.label(cx, "hook-script").unwrap();
    assert!(script.contains("protected=") && script.ends_with("\n\ncargo fmt --check\n"));
    fixture.click(cx, ("hook-moment-choice", 2usize));
    let script = fixture.label(cx, "hook-script").unwrap();
    assert!(
        script.ends_with("\n\ngit lfs pre-push \"$@\"\n"),
        "{script}"
    );
    fixture.click(cx, "hook-add-confirm");
    assert_eq!(fixture.read("pre-push"), Some(script));
    let row = fixture.row(cx, 1);
    assert_eq!(row.as_deref(), Some("Before a push, pre-push, On"));
    let title = fixture.label(cx, "hook-moment");
    assert_eq!(title.as_deref(), Some("Before a push"));
    assert!(fixture.label(cx, "hook-added").is_some());
}

#[gpui_kit::test]
fn the_less_usual_moments_can_be_chosen(cx: &mut TestAppContext) {
    let fixture = open(cx, &[]);
    fixture.show(cx);
    fixture.click(cx, "hook-add");
    fixture.click(cx, ("hook-moment-choice", 5usize));
    fixture.click(cx, ("hook-moment-choice", 3usize));
    let script = fixture.label(cx, "hook-script");
    assert_eq!(script.as_deref(), Some("#!/bin/sh\n"));
    // Nothing was typed: nothing is asked.
    fixture.click(cx, "hooks-close");
    assert_eq!(fixture.label(cx, "hooks-window"), None);
    fixture.show(cx);
    fixture.click(cx, "hook-add");
    fixture.click(cx, "hook-add-cancel");
    assert!(fixture.label(cx, "hooks-none").is_some());
}

#[gpui_kit::test]
fn nothing_is_added_to_a_hook_that_is_no_shell_script(cx: &mut TestAppContext) {
    let script = "#!/usr/bin/env python3\n";
    let fixture = open(cx, &[("pre-commit", script)]);
    fixture.show(cx);
    fixture.click(cx, "hook-add");
    fixture.click(cx, ("hook-moment-choice", 0usize));
    fixture.click(cx, "hook-add-confirm");
    assert_eq!(fixture.read("pre-commit").as_deref(), Some(script));
}

#[gpui_kit::test]
fn a_hook_is_tried_from_the_window(cx: &mut TestAppContext) {
    let hooks = [
        ("pre-commit", "#!/bin/sh\nexit 0\n"),
        ("commit-msg", "#!/bin/sh\necho bad title; exit 1\n"),
    ];
    let fixture = open(cx, &hooks);
    fixture.show(cx);
    fixture.click(cx, "hook-try");
    let said = fixture.label(cx, "hook-tried").unwrap();
    assert!(said.starts_with("Went well in "), "{said}");
    fixture.click(cx, ("hook-row", 1usize));
    assert_eq!(fixture.label(cx, "hook-tried"), None);
    fixture.click(cx, "hook-try");
    let wrote = fixture.label(cx, "hook-tried-output");
    assert_eq!(wrote.as_deref(), Some("bad title"));
    let last = fixture.label(cx, ("hook-row", 0usize));
    assert!(last.is_some());
}

#[gpui_kit::test]
fn hooks_are_shared_then_left(cx: &mut TestAppContext) {
    let fixture = open(cx, &[("pre-commit", CHECK), ("commit-msg", CHECK)]);
    fixture.show(cx);
    fixture.click(cx, "hooks-share");
    let box_of = |cx: &mut TestAppContext| fixture.label(cx, ("hook-share", 1usize));
    assert_eq!(box_of(cx).as_deref(), Some("commit-msg ✓"));
    fixture.click(cx, ("hook-share-box", 1usize));
    assert_eq!(box_of(cx).as_deref(), Some("commit-msg"));
    fixture.click(cx, "hooks-share-confirm");
    let place = fixture.label(cx, "hooks-place");
    assert_eq!(
        place.as_deref(),
        Some("Folder .githooks, in the repository")
    );
    assert!(fixture.label(cx, "hooks-shared").is_some());
    let staged = git(&fixture.demo, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, ".githooks/.gitattributes\n.githooks/pre-commit");
    fixture.click(cx, "hooks-unshare");
    let place = fixture.label(cx, "hooks-place").unwrap();
    assert!(place.starts_with("Folder .git/hooks"), "{place}");
    // Nothing is said of hooks that were shared from here.
    fixture.click(cx, "hooks-close");
    assert_eq!(fixture.label(cx, ("notification-title", 0usize)), None);
}

#[gpui_kit::test]
fn hooks_of_a_repository_are_shown_in_full_before_they_run(cx: &mut TestAppContext) {
    let brought = |demo: &Path| {
        fluxio_git::hooks::save(&demo.join(".githooks/pre-push"), CHECK).unwrap();
    };
    let fixture = open_with(cx, &[], brought);
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("This repository brings 1 hook"));
    fixture.click(cx, ("notification-hooks", 0usize));
    let script = fixture.label(cx, ("hook-offered", 0usize));
    assert_eq!(script, Some(format!("pre-push\n{CHECK}")));
    assert_eq!(
        git(&fixture.demo, &["config", "core.hooksPath"]),
        ".git/hooks"
    );
    fixture.click(cx, "hooks-activate");
    assert_eq!(
        git(&fixture.demo, &["config", "core.hooksPath"]),
        ".githooks"
    );
    let row = fixture.row(cx, 0);
    assert_eq!(row.as_deref(), Some("Before a push, pre-push, On"));
    fixture.click(cx, "hooks-close");

    // Another version comes with a commit made elsewhere.
    let changed = CHECK.replace("fmt", "test");
    fluxio_git::hooks::save(&fixture.demo.join(".githooks/pre-push"), &changed).unwrap();
    fluxio_git::hooks::save(&fixture.demo.join(".githooks/commit-msg"), CHECK).unwrap();
    git(
        &fixture.demo,
        &["commit", "-q", "--allow-empty", "--no-verify", "-m", "x"],
    );
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    let id = |name| (name, 1usize);
    let title = fixture.label(cx, id("notification-title"));
    assert_eq!(title.as_deref(), Some("The shared hooks have changed"));
    let text = fixture.label(cx, id("notification-text"));
    assert_eq!(
        text.as_deref(),
        Some("Changed: pre-push\nAdded: commit-msg")
    );
}
