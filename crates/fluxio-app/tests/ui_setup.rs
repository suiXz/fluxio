mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use common::make_demo;
use fluxio_app::git_choice::{GitSearch, current_git};
use fluxio_app::i18n::{apply_language, current_language};
use fluxio_app::settings::{Appearance, Language, Settings, SettingsDir};
use fluxio_app::ui::settings_window::open_settings;
use fluxio_app::ui::workspace::open_workspace_window;
use fluxio_app::ui::{actions, theme};
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, MouseButton, TestAppContext};

/// The current language is global: these tests run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

struct Fixture {
    _guard: MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    /// Programs the next search finds; the first one is the terminal's.
    installed: Arc<Mutex<Vec<&'static str>>>,
}

fn program(path: &Path) -> GitProgram {
    GitProgram {
        path: path.to_path_buf(),
        version: format!("2.{}", path.display().to_string().len()),
    }
}

/// Launches Fluxio on a computer with these git programs; `prepare` changes the saved settings.
fn launch(
    cx: &mut TestAppContext,
    installed: &[&'static str],
    prepare: impl FnOnce(&mut Settings, &Path),
) -> Fixture {
    let guard = LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let settings_dir = dir.path().join("settings");
    let mut settings = Settings::default();
    prepare(&mut settings, dir.path());
    settings.save(&settings_dir).unwrap();
    let installed = Arc::new(Mutex::new(installed.to_vec()));
    let gits = installed.clone();
    let handle = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(SettingsDir(settings_dir.clone()));
        cx.set_global(GitSearch {
            find: Arc::new(move |picked| {
                let gits = gits.lock().unwrap();
                let paths = gits.iter().map(PathBuf::from);
                GitPrograms {
                    programs: paths
                        .chain(picked.map(Path::to_path_buf))
                        .filter(|path| !path.starts_with("/gone"))
                        .map(|path| program(&path))
                        .collect(),
                    terminal: gits.first().map(PathBuf::from),
                    env: Default::default(),
                }
            }),
            check: Arc::new(|path| path.ends_with("git").then(|| program(path))),
        });
        apply_language(settings.language);
        theme::apply_appearance(settings.appearance, cx);
        actions::bind_keys(cx);
        open_workspace_window(settings_dir, None, cx).unwrap()
    });
    cx.run_until_parked();
    Fixture {
        _guard: guard,
        dir,
        handle,
        installed,
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        apply_language(Language::En);
    }
}

impl Fixture {
    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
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
}

const BREW: &str = "/opt/homebrew/bin/git";
const APPLE: &str = "/usr/bin/git";

#[gpui_kit::test]
fn the_first_launch_asks_for_language_appearance_and_git(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW, APPLE], |_, _| {});
    assert!(fixture.label(cx, "setup").is_some());
    assert_eq!(fixture.label(cx, "welcome"), None);
    // The git of the terminal is chosen beforehand.
    assert!(
        fixture
            .label(cx, ("setup-git", 0usize))
            .unwrap()
            .ends_with('✓')
    );
    assert!(
        !fixture
            .label(cx, ("setup-git", 1usize))
            .unwrap()
            .ends_with('✓')
    );
    assert!(fixture.label(cx, "setup-terminal-git").is_some());

    fixture.click(cx, ("setup-language", Language::Fr as usize));
    assert_eq!(current_language(), Language::Fr);
    fixture.click(cx, ("setup-appearance", Appearance::Light as usize));
    fixture.click(cx, ("setup-git", 1usize));
    assert!(
        fixture
            .label(cx, ("setup-git", 1usize))
            .unwrap()
            .ends_with('✓')
    );
    assert!(!fixture.settings().welcomed, "the screen was not left yet");
    fixture.click(cx, "setup-start");

    assert_eq!(fixture.label(cx, "setup"), None);
    assert!(fixture.label(cx, "welcome").is_some());
    let settings = fixture.settings();
    assert!(settings.welcomed);
    assert_eq!(settings.language, Language::Fr);
    assert_eq!(settings.appearance, Appearance::Light);
    assert_eq!(settings.git, Some(APPLE.into()));
}

#[gpui_kit::test]
fn leaving_at_once_keeps_the_git_of_the_terminal(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW, APPLE], |_, _| {});
    fixture.click(cx, "setup-start");
    assert_eq!(fixture.settings().git, Some(BREW.into()));
}

#[gpui_kit::test]
fn the_screen_is_shown_once(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |settings, _| settings.welcomed = true);
    assert_eq!(fixture.label(cx, "setup"), None);
    assert!(fixture.label(cx, "welcome").is_some());
}

#[gpui_kit::test]
fn after_an_update_the_tabs_come_back_once_the_screen_is_left(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |settings, dir| {
        let demo = make_demo(dir).canonicalize().unwrap();
        settings.appearance = Appearance::Dark;
        settings.session.tabs = vec![demo];
    });
    let dark = ("setup-appearance", Appearance::Dark as usize);
    assert!(fixture.label(cx, dark).unwrap().ends_with('✓'));
    assert_eq!(fixture.label(cx, "commit-list"), None);
    fixture.click(cx, "setup-start");
    assert!(fixture.label(cx, "commit-list").is_some());
    assert_eq!(fixture.settings().session.tabs.len(), 1);
    // The keyboard goes to the repository.
    cx.update_window(fixture.handle, |_, window, cx| window.press("cmd-f", cx))
        .unwrap();
    assert!(fixture.label(cx, "search-bar").is_some());
}

#[gpui_kit::test]
fn without_git_the_screen_helps_and_searches_again(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[], |_, _| {});
    assert!(fixture.label(cx, "setup-no-git").is_some());
    fixture.installed.lock().unwrap().push(APPLE);
    fixture.click(cx, "setup-search-again");
    assert_eq!(fixture.label(cx, "setup-no-git"), None);
    assert!(fixture.label(cx, ("setup-git", 0usize)).is_some());
}

#[gpui_kit::test]
fn the_screen_can_be_left_without_git(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[], |_, _| {});
    fixture.click(cx, "setup-start");
    assert_eq!(fixture.label(cx, "setup"), None);
    assert_eq!(fixture.settings().git, None);
}

#[gpui_kit::test]
fn another_git_can_be_picked_and_other_files_are_refused(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    fixture.click(cx, "setup-other-git");
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/photo.jpg".into()]));
    cx.run_until_parked();
    assert_eq!(
        fixture.label(cx, "not-git").as_deref(),
        Some("/tmp/photo.jpg is not git.")
    );
    assert_eq!(fixture.settings().git, None);

    fixture.click(cx, "setup-other-git");
    cx.simulate_path_prompt_response(|_| Some(vec!["/custom/git".into()]));
    cx.run_until_parked();
    assert_eq!(fixture.label(cx, "not-git"), None);
    assert!(
        fixture
            .label(cx, ("setup-git", 1usize))
            .unwrap()
            .ends_with('✓')
    );
    assert_eq!(fixture.settings().git, Some("/custom/git".into()));
}

#[gpui_kit::test]
fn a_git_that_is_gone_gives_way_to_the_terminal_one(cx: &mut TestAppContext) {
    for (chosen, used) in [(APPLE, APPLE), ("/gone/git", BREW)] {
        let _fixture = launch(cx, &[BREW, APPLE], |settings, _| {
            settings.welcomed = true;
            settings.git = Some(chosen.into());
        });
        cx.update(fluxio_app::git_choice::search_again);
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(current_git(cx).unwrap().path, Path::new(used)));
    }
}

#[gpui_kit::test]
fn git_is_changed_in_settings(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW, APPLE], |settings, _| settings.welcomed = true);
    cx.update(open_settings);
    cx.run_until_parked();
    let settings = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != fixture.handle)
        .expect("settings window");
    let names = [BREW, APPLE].map(|path| {
        let version = program(Path::new(path)).version;
        format!("{version} — {path}")
    });
    for label in [format!("Git to use: {}", names[0]), names[1].clone()] {
        cx.update_window(settings, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(&label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(fixture.settings().git, Some(APPLE.into()));
}
