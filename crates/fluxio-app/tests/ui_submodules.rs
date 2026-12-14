mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_test_window};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::workspace::{Unwatched, Workspace};
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    main: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// `app` holding `lib` in `vendor/lib` and `docs` in `vendor/docs`, `lib` one commit behind its
/// remote, `docs` never cloned; open in a window once `change` has run on `app`.
fn open_after(cx: &mut TestAppContext, change: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (lib, docs, main) = (root.join("lib"), root.join("docs"), root.join("app"));
    for repo in [&lib, &docs, &main] {
        std::fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        git(repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
    }
    let allow = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    for (repo, path) in [(&lib, "vendor/lib"), (&docs, "vendor/docs")] {
        git(
            &main,
            &[&allow[..], &[repo.to_str().unwrap(), path]].concat(),
        );
    }
    git(&main, &["commit", "-q", "-m", "add submodules"]);
    git(&main, &["submodule", "deinit", "-q", "--", "vendor/docs"]);
    git(&lib, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let sub = main.join("vendor/lib");
    git(&sub, &["fetch", "-q", "origin"]);
    git(&sub, &["checkout", "-q", "origin/main"]);
    change(&main);
    let settings = root.join("settings");
    cx.update(fluxio_app::ui::actions::bind_keys);
    // A clone takes longer than the watcher's delay, whose thread the test scheduler refuses.
    cx.update(|cx| cx.set_global(Unwatched));
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let program = root.join("git-allowing-files");
    let script = "#!/bin/sh\nexec git -c protocol.file.allow=always \"$@\"\n";
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| GitPrograms {
                programs: vec![GitProgram {
                    path: program.clone(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    let fixture = Fixture {
        _dir: dir,
        main,
        handle,
        workspace,
    };
    fixture.open(cx, &fixture.main.clone());
    fixture
}

fn open(cx: &mut TestAppContext) -> Fixture {
    open_after(cx, |_| {})
}

fn row(path: &str) -> ElementId {
    ElementId::Name(format!("submodule:{path}").into())
}

fn badge(path: &str) -> ElementId {
    ElementId::Name(format!("submodule-state:{path}").into())
}

impl Fixture {
    fn open(&self, cx: &mut TestAppContext, path: &Path) {
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| workspace.open_recent(path, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> String {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .unwrap()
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

    fn tabs(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..10usize)
            .map_while(|i| {
                self.shows(cx, ("tab", i))
                    .then(|| self.label(cx, ("tab", i)))
            })
            .collect()
    }
}

#[gpui_kit::test]
fn the_section_lists_each_submodule_with_what_it_needs(cx: &mut TestAppContext) {
    let f = open(cx);
    assert_eq!(f.label(cx, "section:Submodules"), "Submodules 2");
    assert!(f.shows(cx, row("vendor/docs")));
    assert_eq!(f.label(cx, badge("vendor/docs")), "not initialized");
    assert_eq!(f.label(cx, badge("vendor/lib")), "other commit ↑1");
}

#[gpui_kit::test]
fn an_up_to_date_submodule_has_no_badge(cx: &mut TestAppContext) {
    let f = open_after(cx, |main| {
        git(&main.join("vendor/lib"), &["checkout", "-q", "HEAD~1"]);
    });
    assert!(f.shows(cx, row("vendor/lib")));
    assert!(!f.shows(cx, badge("vendor/lib")));
}

#[gpui_kit::test]
fn no_section_without_a_submodule(cx: &mut TestAppContext) {
    let f = open_after(cx, |main| {
        for path in ["vendor/lib", "vendor/docs"] {
            git(main, &["rm", "-q", "-f", path]);
        }
        git(main, &["commit", "-q", "-m", "no submodules"]);
    });
    assert!(!f.shows(cx, "section:Submodules"));
}

#[gpui_kit::test]
fn a_double_click_opens_a_cloned_submodule_in_a_marked_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.double_click(cx, row("vendor/docs"));
    assert_eq!(f.tabs(cx), ["app"]);
    f.double_click(cx, row("vendor/lib"));
    assert_eq!(f.tabs(cx), ["app", "lib"]);
    assert!(!f.shows(cx, ("tab-submodule", 0usize)));
    assert_eq!(f.label(cx, ("tab-submodule", 1usize)), "Submodule of app");
}

#[gpui_kit::test]
fn the_menu_copies_the_url_and_opens_the_tab(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, row("vendor/lib"), "Copy URL");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    let lib = f.main.parent().unwrap().join("lib");
    assert_eq!(copied.as_deref(), lib.to_str());
    f.choose(cx, row("vendor/lib"), "Copy Path");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), f.main.join("vendor/lib").to_str());
    f.choose(cx, row("vendor/lib"), "Open in a Tab");
    assert_eq!(f.tabs(cx), ["app", "lib"]);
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

    fn lib_head(&self) -> String {
        git(&self.main.join("vendor/lib"), &["rev-parse", "HEAD"])
    }
}

#[gpui_kit::test]
fn a_changed_submodule_shows_its_commits_not_lines(cx: &mut TestAppContext) {
    let f = open(cx);
    let expected = git(&f.main, &["rev-parse", "HEAD:vendor/lib"]);
    let current = f.lib_head();
    f.click(cx, "working-row");
    assert!(f.shows(cx, "submodule-mark:vendor/lib"));
    f.click(cx, ("unstaged-file", 0usize));
    assert!(f.shows(cx, "diff-submodule"));
    let title = format!("vendor/lib : {} → {}", &expected[..7], &current[..7]);
    assert_eq!(f.label(cx, "diff-submodule-title"), title);
    assert_eq!(f.label(cx, "diff-submodule-status"), "Commits ahead: 1");
    let row = ElementId::Name(format!("submodule-commit:{current}").into());
    assert_eq!(f.label(cx, row), "second");
    f.click(cx, "diff-open-submodule");
    assert_eq!(f.tabs(cx), ["app", "lib"]);
}

#[gpui_kit::test]
fn discarding_a_submodule_puts_it_back_on_its_commit(cx: &mut TestAppContext) {
    let f = open(cx);
    let expected = git(&f.main, &["rev-parse", "HEAD:vendor/lib"]);
    f.click(cx, "working-row");
    f.choose(cx, ("unstaged-file", 0usize), "Discard…");
    f.click(cx, "prompt-confirm");
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title, "Submodules updated");
    assert_eq!(f.lib_head(), expected);
}

#[gpui_kit::test]
fn a_submodule_in_conflict_keeps_the_commit_of_the_side_chosen(cx: &mut TestAppContext) {
    let theirs = std::cell::RefCell::new(String::new());
    let f = open_after(cx, |main| {
        let sub = main.join("vendor/lib");
        git(main, &["switch", "-q", "-c", "other"]);
        git(main, &["commit", "-q", "-am", "lib forward"]);
        *theirs.borrow_mut() = git(&sub, &["rev-parse", "HEAD"]);
        git(main, &["switch", "-q", "main"]);
        git(&sub, &["checkout", "-q", "HEAD~1"]);
        git(&sub, &["commit", "-q", "--allow-empty", "-m", "elsewhere"]);
        git(main, &["commit", "-q", "-am", "lib elsewhere"]);
        let _ = std::process::Command::new("git")
            .current_dir(main)
            .args(["merge", "-q", "other"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.test")
            .output();
    });
    assert_eq!(f.label(cx, badge("vendor/lib")), "in conflict");
    f.click(cx, "working-row");
    f.click(cx, ("unstaged-file", 0usize));
    f.click(cx, "conflict-keep-right");
    let staged = git(&f.main, &["rev-parse", ":vendor/lib"]);
    assert_eq!(staged, *theirs.borrow());
}

#[gpui_kit::test]
fn the_menus_initialize_update_and_synchronize(cx: &mut TestAppContext) {
    let f = open(cx);
    let expected = git(&f.main, &["rev-parse", "HEAD:vendor/lib"]);
    f.choose(cx, row("vendor/lib"), "Update");
    assert_eq!(f.lib_head(), expected);
    assert!(!f.shows(cx, badge("vendor/lib")));
    f.choose(cx, row("vendor/docs"), "Initialize");
    assert!(!f.shows(cx, badge("vendor/docs")));
    assert!(f.main.join("vendor/docs/.git").exists());
    f.choose(cx, "section:Submodules", "Synchronize URLs");
    let synced = f.label(cx, ("notification-title", 2usize));
    assert_eq!(synced, "Submodule URLs synchronized");
}

#[gpui_kit::test]
fn updating_all_initializes_and_updates_each_one(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, "section:Submodules", "Update All Submodules");
    assert!(!f.shows(cx, badge("vendor/lib")));
    assert!(!f.shows(cx, badge("vendor/docs")));
}

#[gpui_kit::test]
fn a_double_click_on_a_submodule_never_cloned_offers_to_initialize_it(cx: &mut TestAppContext) {
    let f = open(cx);
    f.double_click(cx, row("vendor/docs"));
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title, "Submodule vendor/docs is not initialized");
    f.click(cx, ("notification-submodules", 0usize));
    assert!(f.main.join("vendor/docs/.git").exists());
    f.double_click(cx, row("vendor/docs"));
    assert_eq!(f.tabs(cx), ["app", "docs"]);
}

/// `lib` up to date on `main`, one commit further on the branch `forward`.
fn open_before_switch(cx: &mut TestAppContext, change: impl FnOnce(&Path)) -> Fixture {
    open_after(cx, |main| {
        git(main, &["switch", "-q", "-c", "forward"]);
        git(main, &["commit", "-q", "-am", "lib forward"]);
        git(main, &["switch", "-q", "main"]);
        git(&main.join("vendor/lib"), &["checkout", "-q", "HEAD~1"]);
        change(main);
    })
}

impl Fixture {
    fn switch_to_forward(&self, cx: &mut TestAppContext) {
        let branch = "forward".to_owned();
        cx.update(|cx| {
            let view = self.workspace.read(cx).active_repo().cloned().unwrap();
            view.update(cx, |view, cx| {
                view.run_action(fluxio_git::actions::GitAction::Switch { branch }, cx)
            });
        });
        cx.run_until_parked();
    }

    fn update_automatically(&self) {
        let dir = self.main.parent().unwrap().join("settings");
        let mut settings = fluxio_app::settings::Settings::load(&dir);
        settings.update_submodules_automatically = true;
        settings.save(&dir).unwrap();
    }

    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        let shown: Vec<usize> = (0..6usize)
            .filter(|&i| self.shows(cx, ("notification-title", i)))
            .collect();
        shown
            .into_iter()
            .map(|i| self.label(cx, ("notification-title", i)))
            .collect()
    }
}

#[gpui_kit::test]
fn a_switch_that_moves_a_submodule_says_so_with_a_button(cx: &mut TestAppContext) {
    let f = open_before_switch(cx, |_| {});
    let before = f.lib_head();
    assert!(!f.shows(cx, badge("vendor/lib")));
    f.switch_to_forward(cx);
    assert_eq!(f.lib_head(), before);
    assert_eq!(f.label(cx, badge("vendor/lib")), "other commit ↓1");
    let titles = f.titles(cx);
    assert_eq!(titles[1], "Submodule vendor/lib is no longer up to date");
    f.click(cx, ("notification-submodules", 1usize));
    assert_eq!(
        f.lib_head(),
        git(&f.main, &["rev-parse", "HEAD:vendor/lib"])
    );
    assert!(!f.shows(cx, badge("vendor/lib")));
}

#[gpui_kit::test]
fn with_the_setting_a_switch_updates_the_submodules(cx: &mut TestAppContext) {
    let f = open_before_switch(cx, |_| {});
    f.update_automatically();
    f.switch_to_forward(cx);
    assert_eq!(
        f.lib_head(),
        git(&f.main, &["rev-parse", "HEAD:vendor/lib"])
    );
    assert!(f.titles(cx).contains(&"Submodules updated".to_owned()));
}

#[gpui_kit::test]
fn with_the_setting_a_modified_submodule_is_left_and_named(cx: &mut TestAppContext) {
    let f = open_before_switch(cx, |main| {
        std::fs::write(main.join("vendor/lib/notes.txt"), "mine").unwrap();
    });
    f.update_automatically();
    let before = f.lib_head();
    f.switch_to_forward(cx);
    assert_eq!(f.lib_head(), before);
    assert!(
        f.titles(cx)
            .contains(&"Submodules left as they are".to_owned())
    );
    let text = f.label(cx, ("notification-text", 1usize));
    assert_eq!(text, "vendor/lib: changes of their own would be lost.");
}

impl Fixture {
    /// Types in a field of the open window, over what is there.
    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        let select_all = match cfg!(target_os = "macos") {
            true => "cmd-a",
            false => "ctrl-a",
        };
        self.click(cx, field);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(select_all, cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn lib_url(&self) -> String {
        self.main
            .parent()
            .unwrap()
            .join("lib")
            .display()
            .to_string()
    }
}

#[gpui_kit::test]
fn the_section_adds_a_submodule_in_a_folder_named_after_the_repository(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, "section:Submodules", "Add Submodule…");
    assert_eq!(f.label(cx, "prompt-title"), "Add a submodule");
    f.type_in(cx, "submodule-url", &format!("{}/", f.lib_url()));
    f.click(cx, "prompt-confirm");
    assert!(f.main.join("lib/.git").exists());
    let text = f.label(cx, ("notification-text", 0usize));
    assert_eq!(text, "lib: commit it with .gitmodules.");
    assert_eq!(f.label(cx, "section:Submodules"), "Submodules 3");
    let staged = git(&f.main, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, ".gitmodules\nlib");
}

#[gpui_kit::test]
fn the_add_window_refuses_a_folder_outside_or_not_empty(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, "section:Submodules", "Add Submodule…");
    f.type_in(cx, "submodule-url", &f.lib_url());
    f.type_in(cx, "submodule-folder", "vendor/lib");
    assert_eq!(f.label(cx, "submodule-error"), "This folder is not empty.");
    f.type_in(cx, "submodule-folder", "../elsewhere");
    let outside = "A submodule folder must be inside the repository.";
    assert_eq!(f.label(cx, "submodule-error"), outside);
    f.type_in(cx, "submodule-folder", "libs/parser");
    f.type_in(cx, "submodule-branch", "bad..name");
    assert_eq!(
        f.label(cx, "submodule-error"),
        "Git does not accept this name."
    );
    f.click(cx, "prompt-confirm");
    assert!(!f.main.join("libs").exists());
}

#[gpui_kit::test]
fn a_removal_not_committed_is_undone(cx: &mut TestAppContext) {
    let f = open(cx);
    f.choose(cx, row("vendor/lib"), "Remove Submodule…");
    assert_eq!(
        f.label(cx, "prompt-title"),
        "Remove the submodule vendor/lib?"
    );
    assert!(!f.shows(cx, "prompt-warning"));
    assert_eq!(f.label(cx, "prompt-confirm"), "Remove");
    f.click(cx, "prompt-confirm");
    assert!(!f.main.join("vendor/lib").exists());
    assert!(!f.shows(cx, row("vendor/lib")));
    f.click(cx, ("notification-undo", 0usize));
    assert!(f.main.join("vendor/lib/.git").exists());
    assert_eq!(git(&f.main, &["status", "--porcelain"]), "");
    assert!(f.shows(cx, row("vendor/lib")));
}

#[gpui_kit::test]
fn removing_a_submodule_with_work_says_what_is_lost(cx: &mut TestAppContext) {
    let f = open_after(cx, |main| {
        let sub = main.join("vendor/lib");
        std::fs::write(sub.join("notes.txt"), "mine").unwrap();
        git(&sub, &["commit", "-q", "--allow-empty", "-m", "local"]);
    });
    f.choose(cx, row("vendor/lib"), "Remove Submodule…");
    let warning = "Changed or untracked, lost for good: 1 file.\nCommits no remote has: 1. \
                   They stay only in the clone kept in .git/modules.";
    assert_eq!(f.label(cx, "prompt-warning"), warning);
    assert_eq!(f.label(cx, "prompt-confirm"), "Remove Anyway");
    f.click(cx, "prompt-confirm");
    assert!(!f.main.join("vendor/lib").exists());
}
