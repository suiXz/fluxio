mod common;

use std::path::{Path, PathBuf};

use common::apps::Computer;
use common::{git, make_demo, menu_items, open_test_window, with_git};
use fluxio_app::host::System;
use fluxio_app::settings::{Column, Settings, SkinName, settings_dir};
use fluxio_app::ui::actions::{bind_keys, install_menus, register_app_actions};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::shortcuts::written;
use fluxio_app::ui::theme::skin;
use fluxio_app::ui::workspace::Workspace;
use fluxio_core::Head;
use gpui_kit::component::IndexPath;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, MouseButton, TestAppContext, point, px};

struct Fixture {
    _dir: tempfile::TempDir,
    /// Applications files can be opened in.
    _apps: Option<tempfile::TempDir>,
    demo: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

/// A window without any repository.
fn blank(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    cx.update(bind_keys);
    let settings = dir.path().join("settings");
    let global = fluxio_app::settings::SettingsDir(settings.clone());
    cx.update(|cx| cx.set_global(global));
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    cx.update(with_git);
    Fixture {
        _dir: dir,
        _apps: None,
        demo,
        handle,
        workspace,
    }
}

/// A window on the demo repository, once `prepare` has changed it.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let f = blank(cx);
    prepare(&f.demo);
    cx.update_window(f.handle, |_, window, cx| {
        f.workspace
            .update(cx, |w, cx| w.open_recent(&f.demo, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    f
}

impl Fixture {
    fn repo(&self, cx: &mut TestAppContext) -> Entity<RepoView> {
        cx.update(|cx| self.workspace.read(cx).active_repo().unwrap().clone())
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(keys, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Opens the palette, then types.
    fn ask(&self, cx: &mut TestAppContext, text: &str) {
        self.press(cx, "secondary-p");
        assert!(self.is_open(cx));
        self.type_text(cx, text);
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.workspace.read(cx).palette().is_some())
    }

    /// Lines on screen, group after group.
    fn lines(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let places = (0..4).flat_map(|s| (0..90).map(move |r| IndexPath::new(r).section(s)));
            places
                .filter_map(|place| Some(window.try_find(place)?.label()?.to_owned()))
                .collect()
        })
        .unwrap()
    }

    fn label_of(&self, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            Some(window.try_find(id)?.label()?.to_owned())
        })
        .unwrap()
    }

    fn click_at(&self, cx: &mut TestAppContext, x: f32, y: f32) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let place = point(px(x), px(y));
            window.pointer_move(place, None, cx);
            window.pointer_down(place, MouseButton::Left, cx);
            window.pointer_up(place, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// A merge of `side` into `main` that stops on a conflict.
fn conflict(demo: &Path) {
    git(demo, &["stash", "-q", "-u"]);
    git(demo, &["switch", "-q", "-c", "side"]);
    std::fs::write(demo.join("clash.txt"), "side\n").unwrap();
    git(demo, &["add", "clash.txt"]);
    git(demo, &["commit", "-q", "-m", "Side"]);
    git(demo, &["switch", "-q", "main"]);
    std::fs::write(demo.join("clash.txt"), "main\n").unwrap();
    git(demo, &["add", "clash.txt"]);
    git(demo, &["commit", "-q", "-m", "Main"]);
    let merge = std::process::Command::new("git")
        .current_dir(demo)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.test"])
        .args(["merge", "-q", "side"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
}

#[gpui_kit::test]
fn the_shortcut_opens_and_closes_it_and_the_keyboard_goes_back(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    cx.update(|cx| {
        install_menus(cx);
        assert_eq!(menu_items(cx, "View")[0], "Command Palette…");
    });
    let repo = f.repo(cx);
    let row = |cx: &mut TestAppContext| cx.update(|cx| repo.read(cx).selected_row());
    f.press(cx, "down");
    let before = row(cx);
    for close in ["escape", "secondary-p"] {
        f.press(cx, "secondary-p");
        assert!(f.is_open(cx));
        // The field keeps ⇥ and the arrows, the graph does not move.
        f.press(cx, "tab");
        f.press(cx, "down");
        assert!(f.is_open(cx));
        assert_eq!(row(cx), before);
        f.press(cx, close);
        assert!(!f.is_open(cx), "{close}");
    }
    f.press(cx, "down");
    assert_eq!(row(cx), before.map(|row| row + 1));
}

#[gpui_kit::test]
fn escape_closes_it_even_with_a_text_and_so_does_a_click_beside(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "pull");
    f.press(cx, "escape");
    assert!(!f.is_open(cx));
    f.press(cx, "secondary-p");
    // On the field, then beside.
    f.click_at(cx, 600., 95.);
    assert!(f.is_open(cx));
    f.click_at(cx, 40., 700.);
    assert!(!f.is_open(cx));
}

#[gpui_kit::test]
fn an_empty_field_lists_the_toolbar(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        git(demo, &["stash", "-q", "-u"]);
        git(demo, &["stash", "clear"]);
    });
    f.press(cx, "secondary-p");
    let lines = f.lines(cx);
    assert_eq!(lines[0], "Fetch All Remotes");
    assert_eq!(lines[3], "Create a Branch Here…");
    assert_eq!(lines[4], "Stash — no uncommitted file");
    assert_eq!(lines[5], "Pop the newest stash — no stash");
    assert_eq!(lines.len(), 6, "{lines:?}");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert_eq!(keys, "↵ run, Esc close");
}

#[gpui_kit::test]
fn enter_runs_the_first_line(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let repo = f.repo(cx);
    let shown =
        |cx: &mut TestAppContext| cx.update(|cx| repo.read(cx).columns().shows(Column::Author));
    let before = shown(cx);
    f.ask(cx, "author");
    assert_eq!(f.lines(cx)[0], "Author Column");
    f.press(cx, "enter");
    assert!(!f.is_open(cx));
    assert_eq!(shown(cx), !before);
}

#[gpui_kit::test]
fn a_click_runs_a_line(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "reflog");
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.click(IndexPath::new(0), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!f.is_open(cx));
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).reflog().is_some()));
}

#[gpui_kit::test]
fn a_command_is_found_in_both_languages(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "reglages");
    assert_eq!(f.lines(cx)[0], "Settings…");
    f.press(cx, "escape");
    f.ask(cx, "settings");
    assert_eq!(f.lines(cx)[0], "Settings…");
    f.press(cx, "escape");
    f.ask(cx, "a propos");
    assert_eq!(f.lines(cx)[0], "About Fluxio");
}

#[gpui_kit::test]
fn a_command_named_as_git_does_is_found_by_everyday_words(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    for (words, name) in [
        ("folders", "Git Sparse-Checkout…"),
        ("dossiers", "Git Sparse-Checkout…"),
        ("open faster", "Git Commit-Graph…"),
        ("ouvrir plus vite", "Git Commit-Graph…"),
        ("message template", "Git Commit Template…"),
        ("modele de message", "Git Commit Template…"),
    ] {
        f.ask(cx, words);
        assert_eq!(f.lines(cx)[0], name, "{words}");
        f.press(cx, "escape");
    }
}

#[gpui_kit::test]
fn a_theme_is_chosen_from_the_palette(cx: &mut TestAppContext) {
    let f = blank(cx);
    cx.update(register_app_actions);
    for name in [SkinName::Galet, SkinName::Lagon] {
        let look = name.skin();
        f.ask(cx, look.name);
        assert_eq!(f.lines(cx)[0], format!("Theme: {}", look.name));
        f.press(cx, "enter");
        cx.update(|cx| assert_eq!(skin(cx), look));
        let saved = cx.update(|cx| Settings::load(&settings_dir(cx)));
        assert_eq!(saved.theme, name);
    }
}

#[gpui_kit::test]
fn more_than_five_lines_are_folded(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "column");
    f.press(cx, "escape");
    f.ask(cx, "a b");
    let folded = f.lines(cx);
    assert!(folded[5].ends_with("more actions"), "{folded:?}");
    let repo = f.repo(cx);
    let selected = cx.update(|cx| repo.read(cx).selected_row());
    f.press(cx, "up");
    f.press(cx, "up");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert_eq!(keys, "↵ show, Esc close");
    f.press(cx, "enter");
    assert!(f.is_open(cx));
    let all = f.lines(cx);
    assert!(all.len() > 7, "{all:?}");
    assert_eq!(all[..5], folded[..5]);
    assert_eq!(cx.update(|cx| repo.read(cx).selected_row()), selected);
}

#[gpui_kit::test]
fn typing_chooses_the_first_line_again(cx: &mut TestAppContext) {
    // Without a remote, the second line is the first that can be used.
    let f = open(cx, |demo| drop(git(demo, &["remote", "remove", "origin"])));
    f.press(cx, "secondary-p");
    assert_eq!(f.lines(cx)[0], "Fetch All Remotes — no remote");
    let zoom = |cx: &mut TestAppContext| cx.update(|cx| f.workspace.read(cx).zoom());
    let before = zoom(cx);
    f.type_text(cx, "zoom");
    assert_eq!(f.lines(cx)[..2], ["Zoom In", "Zoom Out"]);
    f.press(cx, "enter");
    assert!(zoom(cx) > before);
}

#[gpui_kit::test]
fn a_command_that_cannot_be_used_says_why_and_is_skipped(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        git(demo, &["stash", "-q", "-u"]);
        git(demo, &["stash", "clear"]);
    });
    f.ask(cx, "stash");
    let lines = f.lines(cx);
    assert_eq!(lines[0], "Stash — no uncommitted file");
    // Nothing else can be used: ↵ searches the commits.
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| {
        let repo = repo.read(cx);
        assert!(repo.prompt().is_none());
        assert_eq!(repo.search().unwrap().query.text, "stash");
    });
}

#[gpui_kit::test]
fn the_window_of_a_command_keeps_the_keyboard(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "create a branch");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).prompt().is_some()));
    // A question on screen comes first.
    f.press(cx, "secondary-p");
    assert!(!f.is_open(cx));
    f.type_text(cx, "from-palette");
    f.press(cx, "enter");
    let branches = git(&f.demo, &["branch", "--list", "from-palette"]);
    assert!(branches.contains("from-palette"), "{branches}");
}

#[gpui_kit::test]
fn a_force_push_still_asks(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let before = git(&f.demo, &["ls-remote", "origin"]);
    f.ask(cx, "force push");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).prompt().is_some()));
    assert_eq!(git(&f.demo, &["ls-remote", "origin"]), before);
}

#[gpui_kit::test]
fn the_selected_commit_can_be_picked_and_its_id_typed(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let head = git(&f.demo, &["rev-parse", "HEAD"]);
    f.ask(cx, &head[..7]);
    let lines = f.lines(cx);
    assert!(
        lines.iter().any(|l| l.starts_with("Revert This Commit")),
        "{lines:?}"
    );
    let greyed = "Interactive rebase of main from here… — ";
    f.press(cx, "escape");
    f.ask(cx, "interactive rebase from here");
    assert!(f.lines(cx)[0].starts_with(greyed), "{:?}", f.lines(cx));
}

#[gpui_kit::test]
fn the_operation_in_progress_comes_first(cx: &mut TestAppContext) {
    let f = open(cx, conflict);
    f.press(cx, "secondary-p");
    let lines = f.lines(cx);
    assert_eq!(lines[0], "Resolve in Fluxio");
    assert_eq!(lines[1], "Continue — 1 file in conflict");
    assert_eq!(lines[2], "Abort");
    f.type_text(cx, "abort");
    f.press(cx, "enter");
    assert!(!f.demo.join(".git/MERGE_HEAD").exists());
}

#[gpui_kit::test]
fn what_runs_git_waits_for_the_end_of_an_action(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.press(cx, "secondary-p");
    let repo = f.repo(cx);
    cx.update(|cx| repo.update(cx, |repo, cx| repo.fetch(cx)));
    cx.update(|cx| assert!(repo.read(cx).is_acting()));
    // Drawn before git ends: the palette follows the repository.
    let lines = f.lines(cx);
    assert_eq!(lines[0], "Fetch All Remotes — Git is working…");
    assert_eq!(lines[3], "Create a Branch Here…");
    cx.run_until_parked();
    assert_eq!(f.lines(cx)[0], "Fetch All Remotes");
}

#[gpui_kit::test]
fn the_text_goes_to_the_search_of_commits(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let title = git(&f.demo, &["log", "-1", "--format=%s", "v1.0"]);
    f.ask(cx, &title);
    let lines = f.lines(cx);
    assert_eq!(lines, [format!("Search “{title}” in the commits")]);
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert_eq!(keys, "↵ search, Esc close");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| {
        let search = repo.read(cx).search().unwrap();
        assert_eq!(search.query.text, title);
        assert!(!search.matches.is_empty());
    });
}

#[gpui_kit::test]
fn without_a_repository_it_offers_the_application(cx: &mut TestAppContext) {
    let f = blank(cx);
    f.press(cx, "secondary-p");
    let lines = f.lines(cx);
    assert_eq!(lines[0], "Open Repository…");
    assert!(!lines.iter().any(|line| line.contains("Fetch")));
    f.type_text(cx, "zoom in");
    let zoom = |cx: &mut TestAppContext| cx.update(|cx| f.workspace.read(cx).zoom());
    let before = zoom(cx);
    f.press(cx, "enter");
    assert!(zoom(cx) > before);
    f.ask(cx, "clone");
    f.press(cx, "enter");
    // The window that asks what to clone is open.
    f.press(cx, "secondary-p");
    assert!(!f.is_open(cx));
}

#[gpui_kit::test]
fn a_conflict_not_saved_keeps_its_place(cx: &mut TestAppContext) {
    let f = open(cx, conflict);
    f.ask(cx, "resolve in");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    let path =
        |cx: &mut TestAppContext| cx.update(|cx| repo.read(cx).conflict_path().map(str::to_owned));
    assert_eq!(path(cx).as_deref(), Some("clash.txt"));
    let take_left = match cfg!(target_os = "macos") {
        true => "alt-cmd-left",
        false => "alt-left",
    };
    f.press(cx, take_left);
    cx.update(|cx| assert!(repo.read(cx).conflict_unsaved(cx)));
    f.ask(cx, "xyz");
    f.press(cx, "enter");
    assert!(path(cx).is_some());
    f.ask(cx, "xyz");
    f.press(cx, "enter");
    assert!(path(cx).is_none());
    cx.update(|cx| assert!(repo.read(cx).search().is_some()));
}

/// The branch checked out, and the subject of the selected commit.
fn place(f: &Fixture, cx: &mut TestAppContext) -> (String, String) {
    let repo = f.repo(cx);
    let selected = cx.update(|cx| {
        let repo = repo.read(cx);
        let commits = &repo.snapshot().unwrap().commits;
        commits[repo.selected_row().unwrap()].summary.clone()
    });
    (git(&f.demo, &["branch", "--show-current"]), selected)
}

#[gpui_kit::test]
fn a_branch_is_shown_and_only_checked_out_with_command(cx: &mut TestAppContext) {
    let f = open(cx, |demo| drop(git(demo, &["stash", "-q", "-u"])));
    f.ask(cx, "topic/a");
    assert_eq!(f.lines(cx)[0], "topic/a");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    let second = cx.update(|cx| written("secondary-enter", cx));
    let expected = format!("↵ show in the graph, {second} checkout, ⇥ actions, Esc close");
    assert_eq!(keys, expected);
    f.press(cx, "enter");
    assert!(!f.is_open(cx));
    assert_eq!(place(&f, cx), ("main".into(), "Topic a".into()));
    f.ask(cx, "topic/b");
    f.press(cx, "secondary-enter");
    assert!(!f.is_open(cx));
    assert_eq!(git(&f.demo, &["branch", "--show-current"]), "topic/b");
    // The current branch has nothing to check out.
    f.ask(cx, "topic/b");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert_eq!(keys, "↵ show in the graph, ⇥ actions, Esc close");
    f.press(cx, "secondary-enter");
    assert!(f.is_open(cx));
}

#[gpui_kit::test]
fn a_tag_still_asks_before_its_checkout(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "v1.0");
    assert_eq!(f.lines(cx)[0], "v1.0");
    f.press(cx, "secondary-enter");
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).prompt().is_some()));
    assert_eq!(git(&f.demo, &["branch", "--show-current"]), "main");
}

#[gpui_kit::test]
fn a_hidden_branch_comes_back_to_be_shown(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let repo = f.repo(cx);
    let hidden = |cx: &mut TestAppContext| {
        cx.update(|cx| repo.read(cx).snapshot().unwrap().is_hidden("gh-pages"))
    };
    cx.update(|cx| repo.update(cx, |repo, cx| repo.hide_ref("gh-pages", cx)));
    cx.run_until_parked();
    assert!(hidden(cx));
    f.ask(cx, "gh-pages");
    f.press(cx, "enter");
    assert!(!hidden(cx));
    assert_eq!(place(&f, cx).1, "Publish docs");
}

#[gpui_kit::test]
fn a_branch_of_another_worktree_opens_it(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        drop(git(demo, &["worktree", "add", "-q", "../side", "topic/a"]));
    });
    f.ask(cx, "topic/a");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert!(keys.contains("↵ go to the worktree"), "{keys}");
    f.press(cx, "secondary-enter");
    let repo = f.repo(cx);
    cx.update(|cx| {
        let head = &repo.read(cx).snapshot().unwrap().head;
        assert!(matches!(head, Head::Branch { name, .. } if name == "topic/a"));
    });
}

#[gpui_kit::test]
fn tab_opens_the_actions_of_a_branch_and_comes_back(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    for back in ["escape", "backspace"] {
        f.ask(cx, "topic/a");
        f.press(cx, "tab");
        assert_eq!(f.label_of(cx, "palette-page").as_deref(), Some("topic/a"));
        let lines = f.lines(cx);
        assert_eq!(lines[..2], ["Checkout", "Create a Branch Here…"]);
        // No search of commits here, and nothing folded.
        assert!(lines.len() > 7, "{lines:?}");
        assert!(!lines.iter().any(|l| l.starts_with("Search")), "{lines:?}");
        assert!(lines.contains(&"Merge topic/a into main… — already in main".to_owned()));
        f.press(cx, back);
        assert!(f.is_open(cx));
        assert_eq!(f.label_of(cx, "palette-page"), None);
        assert_eq!(f.lines(cx)[0], "topic/a");
        f.press(cx, "escape");
        assert!(!f.is_open(cx));
    }
    f.ask(cx, "topic/a");
    f.press(cx, "tab");
    f.type_text(cx, "rename");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).prompt().is_some()));
}

#[gpui_kit::test]
fn backspace_erases_what_is_typed_in_a_page_first(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "topic/a");
    f.press(cx, "tab");
    f.type_text(cx, "r");
    f.press(cx, "backspace");
    assert_eq!(f.label_of(cx, "palette-page").as_deref(), Some("topic/a"));
}

#[gpui_kit::test]
fn an_action_asks_for_its_branch(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "merge a branch");
    assert_eq!(f.lines(cx)[0], "Merge a Branch into main…");
    f.press(cx, "enter");
    assert!(f.is_open(cx));
    let lines = f.lines(cx);
    assert!(!lines.contains(&"main".to_owned()), "{lines:?}");
    assert!(lines.contains(&"topic/a — already in main".to_owned()));
    f.type_text(cx, "report");
    f.press(cx, "enter");
    assert!(!f.is_open(cx));
    // The window of the merge, as from the menu.
    let repo = f.repo(cx);
    cx.update(|cx| assert!(repo.read(cx).prompt().is_some()));
    f.press(cx, "escape");
    // The next time, the branch is asked again.
    f.press(cx, "secondary-p");
    assert_eq!(f.lines(cx)[0], "Merge a Branch into main…");
}

#[gpui_kit::test]
fn a_rebase_that_will_not_do_says_why_and_stays(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.ask(cx, "rebase main onto");
    f.press(cx, "enter");
    for (branch, why) in [
        // The history of `main` since then has a merge.
        (
            "feature/report",
            "A merge is in the range: it cannot be kept yet.",
        ),
        ("gh-pages", "It has no commit in common."),
    ] {
        f.type_text(cx, branch);
        // Only looked for once the branch is chosen.
        assert_eq!(f.lines(cx)[0], branch);
        f.press(cx, "enter");
        assert!(f.is_open(cx));
        assert_eq!(f.lines(cx)[0], format!("{branch} — {why}"));
        for _ in branch.chars() {
            f.press(cx, "backspace");
        }
    }
}

#[gpui_kit::test]
fn an_empty_field_starts_with_the_last_choices(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    for text in ["topic/a", "author column", "push", "topic/b", "topic/a"] {
        f.ask(cx, text);
        f.press(cx, "enter");
    }
    f.press(cx, "secondary-p");
    let lines = f.lines(cx);
    // Once each, the last one first, and the toolbar is already below.
    let expected = ["topic/a", "topic/b", "Author Column", "Fetch All Remotes"];
    assert_eq!(lines[..4], expected);
    f.press(cx, "escape");
    git(&f.demo, &["branch", "-D", "topic/a"]);
    let repo = f.repo(cx);
    cx.update(|cx| repo.update(cx, |repo, cx| repo.reload(cx)));
    cx.run_until_parked();
    f.press(cx, "secondary-p");
    assert_eq!(f.lines(cx)[0], "topic/b");
}

/// A modified file, a new one, a deleted one, and an editor.
fn open_files(cx: &mut TestAppContext) -> (Fixture, Computer) {
    let apps = tempfile::tempdir().unwrap();
    let computer = Computer::new(cx, System::HERE, apps.path(), &["Zed"]);
    let mut f = open(cx, |demo| {
        std::fs::create_dir_all(demo.join("palette")).unwrap();
        for name in ["kept", "changed", "gone"] {
            std::fs::write(demo.join(format!("palette/{name}.txt")), "one\n").unwrap();
        }
        git(demo, &["add", "palette"]);
        git(demo, &["commit", "-q", "-m", "Palette files"]);
        std::fs::write(demo.join("palette/changed.txt"), "two\n").unwrap();
        std::fs::write(demo.join("palette/new.txt"), "new\n").unwrap();
        std::fs::remove_file(demo.join("palette/gone.txt")).unwrap();
    });
    f._apps = Some(apps);
    (f, computer)
}

#[gpui_kit::test]
fn a_file_is_found_with_the_new_ones_and_without_the_deleted_ones(cx: &mut TestAppContext) {
    let (f, _) = open_files(cx);
    f.ask(cx, "palette txt");
    let lines = f.lines(cx);
    let files = ["palette/new.txt", "palette/kept.txt", "palette/changed.txt"];
    assert_eq!(lines[..3], files);
    assert!(lines[3].starts_with("Search"), "{lines:?}");
}

#[gpui_kit::test]
fn a_file_opens_its_history_from_head(cx: &mut TestAppContext) {
    let (f, _) = open_files(cx);
    let repo = f.repo(cx);
    // A commit that has no such file is selected.
    cx.update(|cx| repo.update(cx, |repo, cx| repo.select_row(6, cx)));
    f.ask(cx, "kept");
    assert_eq!(f.lines(cx)[0], "palette/kept.txt");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    let second = cx.update(|cx| written("secondary-enter", cx));
    let expected = format!("↵ history, {second} open in the editor, ⇥ actions, Esc close");
    assert_eq!(keys, expected);
    f.press(cx, "enter");
    cx.update(|cx| {
        let history = repo.read(cx).file_history().unwrap();
        assert_eq!(history.path(), "palette/kept.txt");
        assert_eq!(history.commits().count(), 1);
    });
}

#[gpui_kit::test]
fn a_file_never_committed_opens_its_diff(cx: &mut TestAppContext) {
    let (f, _) = open_files(cx);
    f.ask(cx, "new.txt");
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert!(keys.starts_with("↵ diff"), "{keys}");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| {
        let repo = repo.read(cx);
        assert_eq!(repo.diff_path(), Some("palette/new.txt"));
        assert!(repo.on_working() && repo.file_history().is_none());
    });
}

#[gpui_kit::test]
fn command_enter_opens_a_file_in_the_editor(cx: &mut TestAppContext) {
    let (f, computer) = open_files(cx);
    f.ask(cx, "kept");
    f.press(cx, "secondary-enter");
    assert!(!f.is_open(cx));
    let opened = computer.opened();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].1.ends_with("palette/kept.txt"));
}

#[gpui_kit::test]
fn tab_opens_the_actions_of_a_file(cx: &mut TestAppContext) {
    let (f, _) = open_files(cx);
    let repo = f.repo(cx);
    f.ask(cx, "new.txt");
    f.press(cx, "tab");
    let lines = f.lines(cx);
    assert_eq!(lines[0], "File History — never committed");
    f.press(cx, "escape");
    f.press(cx, "escape");
    f.ask(cx, "changed.txt");
    f.press(cx, "tab");
    let actions = [
        "File History",
        "Blame",
        "Uncommitted Changes",
        "Discard…",
        "Copy Path",
        "Edit",
        "Open in Zed",
    ];
    assert_eq!(f.lines(cx), actions);
    f.type_text(cx, "blame");
    f.press(cx, "enter");
    let blame =
        |cx: &mut TestAppContext| cx.update(|cx| repo.read(cx).blame_path().map(str::to_owned));
    assert_eq!(blame(cx).as_deref(), Some("palette/changed.txt"));
    // Another choice takes the place of the blame.
    f.ask(cx, "changed.txt");
    f.press(cx, "tab");
    f.type_text(cx, "uncommitted");
    f.press(cx, "enter");
    assert_eq!(blame(cx), None);
    cx.update(|cx| assert_eq!(repo.read(cx).diff_path(), Some("palette/changed.txt")));
    // Then the last choices, with the file they are about.
    f.press(cx, "secondary-p");
    assert_eq!(f.lines(cx)[..2], ["Uncommitted Changes", "Blame"]);
}

#[gpui_kit::test]
fn a_renamed_file_keeps_its_history(cx: &mut TestAppContext) {
    let f = open(cx, |demo| {
        std::fs::write(demo.join("before.txt"), "one\ntwo\nthree\n").unwrap();
        git(demo, &["add", "before.txt"]);
        git(demo, &["commit", "-q", "-m", "Before"]);
        git(demo, &["mv", "before.txt", "after.txt"]);
    });
    f.ask(cx, "after.txt");
    f.press(cx, "enter");
    let repo = f.repo(cx);
    cx.update(|cx| {
        let history = repo.read(cx).file_history().unwrap();
        assert_eq!(history.path(), "before.txt");
    });
}

#[gpui_kit::test]
fn the_keys_work_in_a_repository_without_commits(cx: &mut TestAppContext) {
    let f = blank(cx);
    let root = f.demo.with_file_name("new");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    cx.update_window(f.handle, |_, window, cx| {
        f.workspace
            .update(cx, |w, cx| w.open_recent(&root, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    f.press(cx, "secondary-p");
    assert!(f.is_open(cx));
}

#[gpui_kit::test]
fn the_favorites_come_first(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    let demo = fluxio_testkit::real_path(&f.demo);
    let other = demo.with_file_name("other");
    git(demo.parent().unwrap(), &["init", "-q", "other"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "One"]);
    f.ask(cx, "favorites");
    assert_eq!(f.lines(cx)[0], "Add to Favorites");
    f.press(cx, "enter");
    let dir = cx.update(|cx| settings_dir(cx));
    let mut settings = Settings::load(&dir);
    assert_eq!(settings.favorites, std::slice::from_ref(&demo));
    settings.add_favorite(&demo.with_file_name("gone"));
    settings.add_favorite(&other);
    settings.save(&dir).unwrap();

    // The one on screen is left out; ↵ takes the first that is still there.
    f.press(cx, "secondary-p");
    let lines = f.lines(cx);
    assert_eq!(
        lines[..3],
        ["gone — not found", "other", "Fetch All Remotes"]
    );
    let keys = f.label_of(cx, "palette-keys").unwrap();
    assert_eq!(keys, "↵ open, Esc close");
    f.press(cx, "enter");
    let last_opened = || Settings::load(&dir).recent[0].clone();
    assert_eq!(last_opened(), other);

    let name = demo.file_name().unwrap().to_str().unwrap().to_owned();
    f.ask(cx, &name);
    assert_eq!(f.lines(cx)[0], name);
    f.press(cx, "enter");
    assert_eq!(last_opened(), demo);
    f.ask(cx, "favoris");
    assert_eq!(f.lines(cx)[0], "Remove from Favorites");
}
