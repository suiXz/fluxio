mod common;

use std::path::{Path, PathBuf};

use common::{git, open_test_window};
use fluxio_app::settings::{Column, Settings};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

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
    path.canonicalize().unwrap()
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
        ("cmd-2", "beta 3"),
        ("cmd-8", "beta 3"),
        ("cmd-&", "alpha 3"),
        ("cmd-9", "gamma 3"),
    ] {
        tabs.press(cx, key);
        assert_eq!(tabs.top_commit(cx), expected, "after {key}");
    }
}

#[gpui_kit::test]
fn closing_a_tab_shows_its_neighbour(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.click(cx, ("tab-close", 0usize));
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "gamma 3", "the shown tab stays");
    tabs.press(cx, "cmd-1");
    tabs.press(cx, "cmd-w");
    assert_eq!(tabs.top_commit(cx), "gamma 3");
    assert_eq!(tabs.names(cx), ["gamma"]);
    tabs.press(cx, "down");
    assert_eq!(tabs.selected(cx), "gamma 2", "the keyboard follows");
    tabs.press(cx, "cmd-w");
    assert!(cx.windows().is_empty(), "the last tab closes the window");
}

#[gpui_kit::test]
fn closing_a_tab_before_the_shown_one_keeps_it_on_screen(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta", "gamma"]);
    tabs.press(cx, "cmd-2");
    tabs.click(cx, ("tab-close", 0usize));
    assert_eq!(tabs.names(cx), ["beta", "gamma"]);
    assert_eq!(tabs.top_commit(cx), "beta 3");
}

#[gpui_kit::test]
fn close_window_closes_every_tab(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.press(cx, "cmd-shift-w");
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn a_new_tab_lists_the_recent_repositories(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["alpha", "beta"]);
    tabs.press(cx, "cmd-1");
    tabs.press(cx, "cmd-t");
    assert!(tabs.shows(cx, "welcome"));
    assert!(tabs.shows(cx, "tab-blank"));
    assert_eq!(tabs.names(cx), ["alpha", "beta"]);
    tabs.press(cx, "cmd-w");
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
            .contains("no git repository")
    );
    tabs.click(cx, ("tab", 0usize));
    assert_eq!(tabs.top_commit(cx), "alpha 3");
    tabs.press(cx, "cmd-t");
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
    tabs.press(cx, "cmd-1");
    assert!(tabs.shows(cx, "header-sha"));
}

#[gpui_kit::test]
fn repositories_with_the_same_name_show_their_folder(cx: &mut TestAppContext) {
    let tabs = open_tabs(cx, &["one/api", "two/api", "web"]);
    assert_eq!(tabs.names(cx), ["one/api", "two/api", "web"]);
}
