mod common;

use std::path::{Path, PathBuf};

use common::{SYSTEMS, as_if_on, git, open_test_window};
use fluxio_app::settings::{Column, Settings};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, OperatingSystem, TestAppContext,
    point, px,
};

/// A repository with the commits "<name> 1", "<name> 2" and "<name> 3".
fn repository(parent: &Path, name: &str) -> PathBuf {
    let path = parent.join(name);
    std::fs::create_dir_all(path.join("sub")).unwrap();
    git(&path, &["init", "-q", "-b", "main"]);
    let leaf = path.file_name().unwrap().to_str().unwrap();
    for i in 1..=3 {
        let message = format!("{leaf} {i}");
        git(&path, &["commit", "-q", "--allow-empty", "-m", &message]);
    }
    fluxio_testkit::real_path(&path)
}

/// A window as launched from the Dock, with the tabs of the last session.
fn relaunch(cx: &mut TestAppContext, settings: &Path) -> (AnyWindowHandle, Entity<Workspace>) {
    let dir = settings.to_path_buf();
    let opened = open_test_window(cx, |window, cx| {
        cx.new(|cx| {
            let mut workspace = Workspace::new(dir, window, cx);
            workspace.restore(window, cx);
            workspace
        })
    });
    cx.run_until_parked();
    opened
}

struct Tabs {
    _dir: tempfile::TempDir,
    settings: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
    repos: Vec<PathBuf>,
}

/// A window with one tab per name, the last one shown.
fn open_tabs(cx: &mut TestAppContext, names: &[&str]) -> Tabs {
    let dir = tempfile::tempdir().unwrap();
    let repos: Vec<PathBuf> = names.iter().map(|n| repository(dir.path(), n)).collect();
    let settings = dir.path().join("settings");
    cx.update(fluxio_app::ui::actions::bind_keys);
    let settings_dir = settings.clone();
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings_dir, window, cx))
    });
    let tabs = Tabs {
        _dir: dir,
        settings,
        handle,
        workspace,
        repos,
    };
    for repo in &tabs.repos {
        tabs.open(cx, repo);
    }
    tabs
}

impl Tabs {
    fn open(&self, cx: &mut TestAppContext, path: &Path) {
        cx.update_window(self.handle, |_, window, cx| {
            self.workspace
                .update(cx, |workspace, cx| workspace.open_recent(path, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
        // A pause between two keys, so that each selected commit is read.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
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

    /// Names in the tab bar.
    fn names(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..20usize)
            .map_while(|i| {
                self.shows(cx, ("tab", i))
                    .then(|| self.label(cx, ("tab", i)))
            })
            .collect()
    }

    /// Summary of the newest commit on screen.
    fn top_commit(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, ("commit-row", 0usize))
    }

    /// Message of the selected commit.
    fn selected(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, "detail-message")
    }
}

#[gpui_kit::test]
fn a_second_repository_opens_in_a_new_tab(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha"]);
    assert_eq!(tabs.top_commit(cx), "alpha 3");
    assert_eq!(tabs.names(cx), ["alpha"], "one repository has its tab too");
    let beta = repository(tabs._dir.path(), "beta");
    tabs.open(cx, &beta);
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
    assert_eq!(tabs.top_commit(cx), "beta 3");
    assert_eq!(
        Settings::load(&tabs.settings).recent,
        [beta, tabs.repos[0].clone()]
    );
}

#[gpui_kit::test]
fn the_folder_button_opens_a_repository_in_a_tab(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha"]);
    let beta = repository(tabs._dir.path(), "beta");
    assert!(!cx.did_prompt_for_paths());
    tabs.click(cx, "tab-open");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![beta]));
    cx.run_until_parked();
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
    assert_eq!(tabs.top_commit(cx), "beta 3");
}

#[gpui_kit::test]
fn the_welcome_screen_alone_has_no_tab_bar(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &[]);
    assert!(tabs.shows(cx, "welcome"));
    assert!(!tabs.shows(cx, "tab-bar"));
}

#[gpui_kit::test]
fn each_tab_keeps_its_selection_and_takes_the_keyboard(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.click(cx, ("tab", 0usize));
    assert_eq!(tabs.top_commit(cx), "alpha 3");
    tabs.press(cx, "down");
    assert_eq!(tabs.selected(cx), "alpha 2");
    tabs.click(cx, ("tab", 1usize));
    assert_eq!(tabs.selected(cx), "beta 3");
    tabs.press(cx, "down");
    tabs.press(cx, "down");
    assert_eq!(tabs.selected(cx), "beta 1");
    tabs.click(cx, ("tab", 0usize));
    assert_eq!(tabs.selected(cx), "alpha 2");
}

#[gpui_kit::test]
fn a_repository_already_open_is_shown_again(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.open(cx, &tabs.repos[0].join("sub"));
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
    assert_eq!(tabs.top_commit(cx), "alpha 3");
}

#[gpui_kit::test]
fn shortcuts_move_between_tabs(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    for (key, expected) in [
        ("ctrl-tab", "alpha 3"),
        ("ctrl-tab", "beta 3"),
        ("ctrl-shift-tab", "alpha 3"),
        ("ctrl-shift-tab", "gamma 3"),
        ("secondary-2", "beta 3"),
        ("secondary-8", "beta 3"),
        ("secondary-&", "alpha 3"),
        ("secondary-9", "gamma 3"),
    ] {
        tabs.press(cx, key);
        assert_eq!(tabs.top_commit(cx), expected, "after {key}");
    }
}

#[gpui_kit::test]
fn the_digits_of_an_azerty_keyboard_show_the_tabs(cx: &mut TestAppContext) {
    let names = ["t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9"];
    for os in SYSTEMS {
        as_if_on(cx, os);
        let tabs = open_tabs(cx, &names);
        // The digits without ⇧: a PC types `-` for 6, which zooms out.
        let keys = match os {
            OperatingSystem::Mac => ["&", "é", "\"", "'", "(", "§", "è", "!", "ç"],
            _ => ["&", "é", "\"", "'", "(", "6", "è", "_", "ç"],
        };
        for (key, name) in keys.iter().zip(names) {
            tabs.press(cx, &format!("secondary-{key}"));
            assert_eq!(tabs.top_commit(cx), format!("{name} 3"), "{os:?} {key}");
        }
    }
}

#[gpui_kit::test]
fn closing_a_tab_shows_its_neighbour(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.click(cx, ("tab-close", 0usize));
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3", "the shown tab stays");
    tabs.press(cx, "secondary-1");
    tabs.press(cx, "secondary-w");
    assert_eq!(tabs.top_commit(cx), "gamma 3");
    assert_eq!(tabs.names(cx), ["gamma"]);
    tabs.press(cx, "down");
    assert_eq!(tabs.selected(cx), "gamma 2", "the keyboard follows");
    tabs.press(cx, "secondary-w");
    assert!(cx.windows().is_empty(), "the last tab closes the window");
}

#[gpui_kit::test]
fn closing_a_tab_before_the_shown_one_keeps_it_on_screen(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.press(cx, "secondary-2");
    tabs.click(cx, ("tab-close", 0usize));
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "beta 3");
}

#[gpui_kit::test]
fn close_window_closes_every_tab(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.press(cx, "secondary-shift-w");
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn a_new_tab_lists_the_recent_repositories(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.press(cx, "secondary-1");
    tabs.press(cx, "secondary-t");
    assert!(tabs.shows(cx, "welcome"));
    assert!(tabs.shows(cx, "tab-blank"));
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
    tabs.press(cx, "secondary-w");
    assert_eq!(tabs.top_commit(cx), "alpha 3", "back to the tab before");
    assert!(!tabs.shows(cx, "tab-blank"));

    tabs.click(cx, "tab-new");
    tabs.click(cx, ("recent-repo", 0usize));
    assert_eq!(tabs.top_commit(cx), "beta 3");
    assert!(!tabs.shows(cx, "tab-blank"));
}

#[gpui_kit::test]
fn a_folder_that_does_not_open_keeps_the_tabs(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha"]);
    let plain = tempfile::tempdir().unwrap();
    tabs.open(cx, plain.path());
    assert!(
        tabs.label(cx, "welcome-error")
            .contains("No git repository")
    );
    tabs.click(cx, ("tab", 0usize));
    assert_eq!(tabs.top_commit(cx), "alpha 3");
    tabs.press(cx, "secondary-t");
    assert!(
        !tabs.shows(cx, "welcome-error"),
        "the error is not repeated"
    );
}

#[gpui_kit::test]
fn columns_are_the_same_in_every_tab(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    cx.update(|cx| {
        let view = tabs.workspace.read(cx).active_repo().unwrap().clone();
        view.update(cx, |view, cx| view.toggle_column(Column::Sha, cx));
    });
    tabs.press(cx, "secondary-1");
    assert!(tabs.shows(cx, "header-sha"));
}

#[gpui_kit::test]
fn repositories_with_the_same_name_show_their_folder(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["one/api", "two/api", "web"]);
    assert_eq!(tabs.names(cx), ["one/api", "two/api", "web"]);
}

/// Tabs of a window launched from the Dock on an empty session, then one per name.
fn open_session(cx: &mut TestAppContext, names: &[&str]) -> Tabs {
    let mut tabs = open_tabs(cx, &[]);
    (tabs.handle, tabs.workspace) = relaunch(cx, &tabs.settings);
    tabs.repos = names
        .iter()
        .map(|name| repository(tabs._dir.path(), name))
        .collect();
    for repo in &tabs.repos {
        tabs.open(cx, repo);
    }
    tabs
}

impl Tabs {
    fn relaunch(&mut self, cx: &mut TestAppContext) {
        (self.handle, self.workspace) = relaunch(cx, &self.settings);
    }

    /// Closes the window.
    fn quit(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn the_tabs_come_back_at_the_next_launch(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta", "gamma"]);
    tabs.press(cx, "secondary-2");
    tabs.press(cx, "secondary-shift-w");
    tabs.relaunch(cx);
    assert_eq!(tabs.names(cx), ["alpha", "beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "beta 3");
    cx.update(|cx| assert_eq!(tabs.workspace.read(cx).loaded_tabs(), 1));
    tabs.press(cx, "down");
    assert_eq!(tabs.selected(cx), "beta 2", "the keyboard works at once");
    tabs.click(cx, ("tab", 2usize));
    assert_eq!(tabs.top_commit(cx), "gamma 3");
    cx.update(|cx| assert_eq!(tabs.workspace.read(cx).loaded_tabs(), 2));
}

#[gpui_kit::test]
fn closed_tabs_do_not_come_back(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta", "gamma"]);
    tabs.click(cx, ("tab-close", 0usize));
    tabs.relaunch(cx);
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3");
    tabs.press(cx, "secondary-w");
    tabs.press(cx, "secondary-w");
    tabs.relaunch(cx);
    assert!(tabs.shows(cx, "welcome"));
    assert!(!tabs.shows(cx, "tab-bar"));
}

#[gpui_kit::test]
fn a_window_opened_on_a_repository_leaves_the_session_alone(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta"]);
    let gamma = repository(tabs._dir.path(), "gamma");
    let settings = tabs.settings.clone();
    (tabs.handle, tabs.workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    tabs.open(cx, &gamma);
    assert_eq!(tabs.names(cx), ["gamma"]);
    tabs.relaunch(cx);
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
}

#[gpui_kit::test]
fn a_repository_that_disappeared_is_skipped(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta", "gamma"]);
    tabs.quit(cx);
    std::fs::remove_dir_all(&tabs.repos[0]).unwrap();
    tabs.relaunch(cx);
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3");
}

#[gpui_kit::test]
fn a_tab_that_no_longer_opens_is_removed_with_its_error(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta"]);
    tabs.quit(cx);
    std::fs::remove_dir_all(tabs.repos[0].join(".git")).unwrap();
    tabs.relaunch(cx);
    tabs.click(cx, ("tab", 0usize));
    assert!(
        tabs.label(cx, "welcome-error")
            .contains("No git repository")
    );
    assert_eq!(tabs.names(cx), ["beta"]);
    tabs.click(cx, ("tab", 0usize));
    assert_eq!(tabs.top_commit(cx), "beta 3");
}

impl Tabs {
    /// Drags an element of the tab bar onto another one.
    fn drag(&self, cx: &mut TestAppContext, from: impl Into<ElementId>, to: impl Into<ElementId>) {
        let (from, to) = (from.into(), to.into());
        let (start, end) = cx
            .update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                let start = window.find(from).bounds().center();
                let end = window.find(to).bounds().center();
                window.pointer_move(start, None, cx);
                window.pointer_down(start, MouseButton::Left, cx);
                window.pointer_move(start + point(px(8.), px(0.)), Some(MouseButton::Left), cx);
                (start, end)
            })
            .unwrap();
        assert_ne!(start, end);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.pointer_move(end, Some(MouseButton::Left), cx);
            window.render_frame(cx);
            window.pointer_up(end, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_tab_takes_the_place_of_the_one_it_is_dropped_on(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.drag(cx, ("tab", 0usize), ("tab", 1usize));
    assert_eq!(tabs.names(cx), ["beta", "alpha", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3", "the tab shown stays");
    tabs.drag(cx, ("tab", 2usize), ("tab", 0usize));
    assert_eq!(tabs.names(cx), ["gamma", "beta", "alpha"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3");
    tabs.press(cx, "secondary-2");
    assert_eq!(tabs.top_commit(cx), "beta 3");
}

#[gpui_kit::test]
fn a_tab_dropped_beside_the_others_goes_first_or_last(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.drag(cx, ("tab", 0usize), "tab-new");
    assert_eq!(tabs.names(cx), ["beta", "gamma", "alpha"]);
    tabs.press(cx, "secondary-t");
    tabs.drag(cx, ("tab", 0usize), "tab-blank");
    assert_eq!(tabs.names(cx), ["gamma", "alpha", "beta"]);
    assert!(tabs.shows(cx, "welcome"), "the new tab stays on screen");
    tabs.drag(cx, ("tab", 2usize), "tab-open");
    assert_eq!(tabs.names(cx), ["beta", "gamma", "alpha"]);
}

#[gpui_kit::test]
fn the_order_of_the_tabs_comes_back_at_the_next_launch(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta", "gamma"]);
    tabs.drag(cx, ("tab", 2usize), ("tab", 0usize));
    tabs.relaunch(cx);
    assert_eq!(tabs.names(cx), ["gamma", "alpha", "beta"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3");
}

#[gpui_kit::test]
fn moving_a_tab_that_was_never_shown_does_not_read_it(cx: &mut TestAppContext) {
    let mut tabs = open_session(cx, &["alpha", "beta", "gamma"]);
    tabs.relaunch(cx);
    tabs.drag(cx, ("tab", 0usize), ("tab", 1usize));
    assert_eq!(tabs.names(cx), ["beta", "alpha", "gamma"]);
    cx.update(|cx| assert_eq!(tabs.workspace.read(cx).loaded_tabs(), 1));
}

#[gpui_kit::test]
fn the_menu_of_a_tab_changes_the_favorites_and_closes_it(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    let choose = |cx: &mut TestAppContext, entry: &str| {
        cx.update_window(tabs.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(("tab", 0usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(tabs.handle, |_, window, cx| {
            window.render_frame(cx);
            // The button of the tabs has the same name: the menu is drawn last.
            let entry = window.find_all_by_label(entry).pop().unwrap();
            let centre = entry.bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let favorites = || Settings::load(&tabs.settings).favorites;
    choose(cx, "Add to Favorites");
    assert_eq!(favorites(), tabs.repos[..1]);
    assert_eq!(tabs.top_commit(cx), "beta 3", "the tab is not shown");
    choose(cx, "Remove from Favorites");
    assert!(favorites().is_empty());
    choose(cx, "Close Tab");
    assert_eq!(tabs.names(cx), ["beta"]);
}

/// The tab shown, with something typed in "a.txt" and not saved.
fn write_in_a_file(tabs: &Tabs, cx: &mut TestAppContext) {
    let view = tabs
        .workspace
        .read_with(cx, |workspace, _| workspace.active_repo().cloned().unwrap());
    std::fs::write(tabs.repos.last().unwrap().join("a.txt"), "a\n").unwrap();
    cx.update_window(tabs.handle, |_, window, cx| {
        view.update(cx, |view, cx| view.edit_file("a.txt", window, cx));
    })
    .unwrap();
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(tabs.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
    cx.update_window(tabs.handle, |_, window, cx| window.input("x", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.edit_unsaved()));
}

fn answer(tabs: &Tabs, cx: &mut TestAppContext, id: &'static str) {
    cx.update_window(tabs.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_tab_with_a_text_not_saved_asks_before_closing(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["one", "two"]);
    write_in_a_file(&tabs, cx);
    let count = |cx: &mut TestAppContext| tabs.workspace.read_with(cx, |w, _| w.loaded_tabs());
    let close = |cx: &mut TestAppContext| {
        cx.update_window(tabs.handle, |_, window, cx| {
            tabs.workspace
                .update(cx, |workspace, cx| workspace.close_tab(1, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    close(cx);
    assert_eq!(count(cx), 2);
    answer(&tabs, cx, "prompt-cancel");
    assert_eq!(count(cx), 2);
    close(cx);
    answer(&tabs, cx, "prompt-confirm");
    assert_eq!(count(cx), 1);
    let saved = std::fs::read_to_string(tabs.repos[1].join("a.txt")).unwrap();
    assert_eq!(saved, "xa\n");
}

#[gpui_kit::test]
fn a_window_with_a_text_not_saved_asks_before_closing(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["one"]);
    write_in_a_file(&tabs, cx);
    let may_close = cx
        .update_window(tabs.handle, |_, window, cx| {
            tabs.workspace
                .update(cx, |workspace, cx| workspace.may_close_window(window, cx))
        })
        .unwrap();
    assert!(!may_close);
    cx.run_until_parked();
    answer(&tabs, cx, "prompt-other");
    assert!(cx.update_window(tabs.handle, |_, _, _| ()).is_err());
}

#[gpui_kit::test]
fn a_tab_that_runs_a_command_asks_before_closing(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["one", "two"]);
    cx.update(common::with_plain_shell);
    let count = |cx: &mut TestAppContext| tabs.workspace.read_with(cx, |w, _| w.loaded_tabs());
    let close = |cx: &mut TestAppContext| {
        cx.update_window(tabs.handle, |_, window, cx| {
            tabs.workspace
                .update(cx, |workspace, cx| workspace.close_tab(1, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    let view = tabs
        .workspace
        .read_with(cx, |workspace, _| workspace.active_repo().cloned())
        .unwrap();
    answer(&tabs, cx, "terminal-toggle");
    common::wait_for(cx, tabs.handle, |cx| {
        let terminal = view.read(cx).shown_terminal();
        let screen = terminal.and_then(|t| Some(t.read(cx).terminal()?.screen()));
        // cmd.exe leaves an empty row before its prompt.
        screen.is_some_and(|screen| screen.text().iter().any(|row| row.starts_with('$')))
    });
    let sleep = if cfg!(windows) {
        "ping -n 30 127.0.0.1"
    } else {
        "sleep 30"
    };
    cx.update_window(tabs.handle, |_, window, cx| {
        window.input(sleep, cx);
        window.press("enter", cx);
    })
    .unwrap();
    common::wait_for(cx, tabs.handle, |cx| view.read(cx).runs_a_command(cx));

    close(cx);
    answer(&tabs, cx, "prompt-cancel");
    assert_eq!(count(cx), 2);
    assert!(view.read_with(cx, |view, cx| view.runs_a_command(cx)));
    close(cx);
    answer(&tabs, cx, "prompt-confirm");
    assert_eq!(count(cx), 1);
}
