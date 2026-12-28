mod common;

#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use common::{as_if_on, choose_in_menu, make_demo, set_up};
use fluxio_app::command_line::{CommandLine, Installed};
use fluxio_app::git_choice::{GitSearch, current_git};
use fluxio_app::host::desktop_menu::DesktopMenu;
use fluxio_app::i18n::{apply_language, current_language};
use fluxio_app::settings::{Appearance, AutoFetch, Language, Settings, SettingsDir, SkinName};
#[cfg(unix)]
use fluxio_app::ui::command_window::PROFILE_LINE;
use fluxio_app::ui::connections::SshFolder;
use fluxio_app::ui::settings_window::open_settings;
use fluxio_app::ui::workspace::open_workspace_window;
use fluxio_app::ui::{actions, theme};
use fluxio_git::programs::{GitLfs, GitProgram, GitPrograms, TerminalEnv};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, OperatingSystem, TestAppContext};

/// The current language is global: these tests run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

struct Fixture {
    _guard: MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    /// Programs the next search finds; the first one is the terminal's.
    installed: Arc<Mutex<Vec<&'static str>>>,
    /// Where the terminal looks for its commands, once it was asked.
    #[cfg(unix)]
    terminal_path: Arc<Mutex<Option<OsString>>>,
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
    let terminal_path = Arc::new(Mutex::new(None));
    let path = terminal_path.clone();
    let opening = cx.update(|cx| {
        set_up(cx);
        cx.set_global(SettingsDir(settings_dir.clone()));
        cx.set_global(GitSearch {
            find: Arc::new(move |picked| {
                let gits = gits.lock().unwrap();
                let paths = gits.iter().map(PathBuf::from);
                GitPrograms {
                    // Only the app comes with one.
                    lfs: gits.contains(&BUNDLED).then(|| GitLfs {
                        version: "3.8.1".into(),
                        is_bundled: true,
                    }),
                    programs: paths
                        .chain(picked.map(Path::to_path_buf))
                        .filter(|path| !path.starts_with("/gone"))
                        .map(|path| program(&path))
                        .collect(),
                    terminal: gits.first().map(PathBuf::from),
                    env: TerminalEnv {
                        path: path.lock().unwrap().clone(),
                        ..Default::default()
                    },
                }
            }),
            check: Arc::new(|path| path.ends_with("git").then(|| program(path))),
        });
        apply_language(settings.language);
        theme::apply_appearance(settings.appearance, cx);
        actions::bind_keys(cx);
        open_workspace_window(settings_dir, None, cx)
    });
    let (handle, _) = cx.foreground_executor().block_test(opening).unwrap();
    cx.run_until_parked();
    Fixture {
        _guard: guard,
        dir,
        handle,
        installed,
        #[cfg(unix)]
        terminal_path,
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        apply_language(Language::En);
    }
}

impl Fixture {
    fn step(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, "setup-step").expect("the steps are shown")
    }

    fn go_to_git(&self, cx: &mut TestAppContext) {
        self.click(cx, "setup-next");
        self.click(cx, "setup-next");
        assert_eq!(self.step(cx), "Step 3 of 5");
    }

    fn go_to_computer(&self, cx: &mut TestAppContext) {
        self.click(cx, "setup-skip");
        self.click(cx, "setup-back");
        assert_eq!(self.step(cx), "Step 4 of 5");
    }

    /// Leaves without choosing anything.
    fn skip(&self, cx: &mut TestAppContext) {
        self.click(cx, "setup-skip");
        self.click(cx, "setup-later");
    }

    /// The settings window, on one of its pages.
    fn settings_window(&self, cx: &mut TestAppContext, page: usize) -> Shown {
        cx.update(open_settings);
        cx.run_until_parked();
        let windows = cx.update(|cx| cx.windows());
        let window = windows.into_iter().find(|window| *window != self.handle);
        let window = Shown(window.expect("settings window"));
        window.click(cx, ("settings-page", page));
        window
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        Shown(self.handle).click(cx, id);
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        Shown(self.handle).label(cx, id)
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
    }
}

#[derive(Clone, Copy)]
struct Shown(AnyWindowHandle);

impl Shown {
    fn type_in(&self, cx: &mut TestAppContext, id: &'static str, text: &str) {
        self.click(cx, id);
        cx.update_window(self.0, |_, window, cx| {
            window.press("secondary-a", cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.0, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }
}

const BREW: &str = "/opt/homebrew/bin/git";
const APPLE: &str = "/usr/bin/git";

/// A git whose user settings are a file of their own, never those of this computer.
fn git_with(config: &str) -> (tempfile::TempDir, &'static str) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config");
    std::fs::write(&file, config).unwrap();
    let script = format!(
        "unset GIT_CONFIG_COUNT\nGIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL='{}' exec git \"$@\"",
        fluxio_testkit::slashed(&file)
    );
    let program = fluxio_testkit::program(&dir.path().join("git"), &script);
    (dir, program.display().to_string().leak())
}

fn config(git: &(tempfile::TempDir, &'static str)) -> String {
    std::fs::read_to_string(git.0.path().join("config")).unwrap()
}

const SIGNED: &str = "[user]\n\tname = Alice Martin\n\temail = alice@example.com\n";

#[gpui_kit::test]
fn the_first_launch_goes_through_five_steps(cx: &mut TestAppContext) {
    // The transparency is offered on a Mac only.
    as_if_on(cx, OperatingSystem::Mac);
    let git = git_with(SIGNED);
    let fixture = launch(cx, &[git.1, APPLE], |_, _| {});
    assert_eq!(fixture.step(cx), "Step 1 of 5");
    assert_eq!(fixture.label(cx, "welcome"), None);
    assert_eq!(fixture.label(cx, "setup-back"), None);
    fixture.click(cx, ("setup-language", Language::Fr as usize));
    assert_eq!(current_language(), Language::Fr);

    fixture.click(cx, "setup-next");
    assert_eq!(fixture.step(cx), "Étape 2 sur 5");
    assert!(fixture.label(cx, "settings-transparency").is_some());
    fixture.click(cx, ("settings-appearance", Appearance::Light as usize));
    assert_eq!(fixture.settings().appearance, Appearance::Light);
    fixture.click(cx, ("theme", SkinName::Galet as usize));
    assert_eq!(fixture.settings().theme, SkinName::Galet);
    assert_eq!(fixture.label(cx, "settings-transparency"), None);

    fixture.click(cx, "setup-next");
    // The git of the terminal is chosen beforehand.
    let chosen = |fixture: &Fixture, cx: &mut TestAppContext, i: usize| {
        fixture.label(cx, ("setup-git", i)).unwrap().ends_with('✓')
    };
    assert!(chosen(&fixture, cx, 0) && !chosen(&fixture, cx, 1));
    assert!(fixture.label(cx, "setup-terminal-git").is_some());
    // Git already knows who signs.
    assert_eq!(fixture.label(cx, "setup-identity"), None);
    fixture.click(cx, ("setup-git", 1usize));
    assert!(chosen(&fixture, cx, 1));

    let every = |every: AutoFetch| ("auto-fetch", every as usize);
    let ten = fixture.label(cx, every(AutoFetch::Ten));
    assert_eq!(ten.as_deref(), Some("10 min ✓"));
    fixture.click(cx, every(AutoFetch::Thirty));

    fixture.click(cx, "setup-next");
    assert_eq!(fixture.step(cx), "Étape 4 sur 5");
    assert!(fixture.label(cx, "settings-editor").is_some());
    fixture.click(cx, "setup-next");
    assert_eq!(fixture.step(cx), "Étape 5 sur 5");
    assert_eq!(fixture.label(cx, "setup-skip"), None);
    assert!(!fixture.settings().welcomed, "the steps were not left yet");
    fixture.click(cx, "setup-later");

    assert_eq!(fixture.label(cx, "setup"), None);
    assert!(fixture.label(cx, "welcome").is_some());
    let settings = fixture.settings();
    assert!(settings.welcomed);
    assert_eq!(settings.language, Language::Fr);
    assert_eq!(settings.git, Some(APPLE.into()));
    assert_eq!(settings.auto_fetch, AutoFetch::Thirty);
    assert_eq!(config(&git), SIGNED);
}

#[gpui_kit::test]
fn every_step_can_be_seen_again(cx: &mut TestAppContext) {
    let git = git_with(SIGNED);
    let fixture = launch(cx, &[git.1], |_, _| {});
    fixture.click(cx, "setup-skip");
    let steps = [5, 4, 3, 2, 1].map(|step| format!("Step {step} of 5"));
    for step in steps {
        assert_eq!(fixture.step(cx), step);
        if step != "Step 1 of 5" {
            fixture.click(cx, "setup-back");
        }
    }
    // Return goes on, and leaves the last step alone.
    let steps = [2, 3, 4, 5, 5].map(|step| format!("Step {step} of 5"));
    for step in steps {
        Shown(fixture.handle).press(cx, "enter");
        assert_eq!(fixture.step(cx), step);
    }
}

#[gpui_kit::test]
fn skipping_keeps_the_suggested_choices(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW, APPLE], |_, _| {});
    fixture.skip(cx);
    let settings = fixture.settings();
    assert_eq!(settings.git, Some(BREW.into()));
    assert_eq!(settings.auto_fetch, AutoFetch::Ten);
    assert!(settings.auto_fetch_told);
    assert_eq!(settings.appearance, Appearance::default());
    assert_eq!(settings.transparency, None);
    assert!(settings.welcomed);
}

#[gpui_kit::test]
fn a_git_that_signs_nothing_is_given_a_name(cx: &mut TestAppContext) {
    let git = git_with("");
    let fixture = launch(cx, &[git.1], |_, _| {});
    let window = Shown(fixture.handle);
    fixture.go_to_git(cx);
    assert!(fixture.label(cx, "setup-identity").is_some());
    window.type_in(cx, "identity-name", "Alice Martin");
    window.type_in(cx, "identity-email", "alice@example.com");
    // Nothing is written before the step is over.
    fixture.click(cx, "setup-back");
    assert_eq!(config(&git), "");
    fixture.click(cx, "setup-next");
    fixture.click(cx, "setup-next");
    assert_eq!(fixture.step(cx), "Step 4 of 5");
    assert_eq!(config(&git), SIGNED);
    fixture.click(cx, "setup-back");
    assert_eq!(fixture.label(cx, "setup-identity"), None);
}

#[gpui_kit::test]
fn the_name_can_be_left_for_later(cx: &mut TestAppContext) {
    let git = git_with("");
    let fixture = launch(cx, &[git.1], |_, _| {});
    fixture.go_to_git(cx);
    fixture.click(cx, "setup-next");
    assert_eq!(fixture.step(cx), "Step 4 of 5");
    fixture.click(cx, "setup-back");
    Shown(fixture.handle).type_in(cx, "identity-name", "Alice Martin");
    fixture.click(cx, "setup-skip");
    fixture.click(cx, "setup-later");
    assert_eq!(config(&git), "");
}

#[gpui_kit::test]
fn a_name_git_cannot_save_keeps_the_step(cx: &mut TestAppContext) {
    let git = git_with("");
    let fixture = launch(cx, &[git.1], |_, _| {});
    fixture.go_to_git(cx);
    let file = git.0.path().join("config");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    Shown(fixture.handle).type_in(cx, "identity-name", "Alice Martin");
    Shown(fixture.handle).press(cx, "enter");
    assert_eq!(fixture.step(cx), "Step 3 of 5");
    let failure = fixture.label(cx, "identity-failure").unwrap();
    assert!(failure.starts_with("Git could not save them:"), "{failure}");
}

#[gpui_kit::test]
fn the_last_step_starts_a_first_repository(cx: &mut TestAppContext) {
    for (button, form) in [
        ("setup-clone", Some("clone-submodules")),
        ("setup-create", Some("init-folder")),
        ("setup-open", None),
    ] {
        let fixture = launch(cx, &[BREW], |_, _| {});
        fixture.click(cx, "setup-skip");
        fixture.click(cx, button);
        assert_eq!(fixture.label(cx, "setup"), None);
        assert!(fixture.settings().welcomed);
        match form {
            Some(form) => assert!(fixture.label(cx, form).is_some(), "{form}"),
            None => {
                let demo = make_demo(fixture.dir.path());
                cx.simulate_path_prompt_response(|_| Some(vec![demo]));
                cx.run_until_parked();
                assert!(fixture.label(cx, "commit-list").is_some());
            }
        }
    }
}

#[gpui_kit::test]
fn the_steps_shown_again_keep_the_tabs(cx: &mut TestAppContext) {
    let git = git_with(SIGNED);
    let fixture = launch(cx, &[git.1], |settings, dir| {
        settings.welcomed = true;
        settings.appearance = Appearance::Dark;
        settings.session.tabs = vec![fluxio_testkit::real_path(&make_demo(dir))];
    });
    assert!(fixture.label(cx, "commit-list").is_some());
    let settings = fixture.settings_window(cx, 0);
    settings.click(cx, "settings-setup");
    // Asking twice changes nothing.
    settings.click(cx, "settings-setup");
    assert_eq!(fixture.step(cx), "Step 1 of 5");
    assert_eq!(fixture.label(cx, "commit-list"), None);
    fixture.skip(cx);
    assert!(fixture.label(cx, "commit-list").is_some());
    assert_eq!(fixture.settings().session.tabs.len(), 1);
    assert_eq!(fixture.settings().appearance, Appearance::Dark);
}

#[gpui_kit::test]
fn the_steps_open_a_window_when_there_is_none(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |settings, _| settings.welcomed = true);
    let settings = fixture.settings_window(cx, 0);
    cx.update_window(fixture.handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    settings.click(cx, "settings-setup");
    let windows = cx.update(|cx| cx.windows());
    let opened = windows.into_iter().find(|window| *window != settings.0);
    let opened = Shown(opened.expect("a new window"));
    assert_eq!(opened.label(cx, "setup-step").unwrap(), "Step 1 of 5");
}

#[gpui_kit::test]
fn the_name_on_commits_is_changed_in_settings(cx: &mut TestAppContext) {
    let git = git_with(SIGNED);
    let fixture = launch(cx, &[git.1], |settings, _| settings.welcomed = true);
    let settings = fixture.settings_window(cx, 2);
    let shown = |cx: &mut TestAppContext| settings.label(cx, "settings-identity");
    assert_eq!(shown(cx).unwrap(), "Alice Martin <alice@example.com>");
    settings.click(cx, "identity-edit");
    settings.type_in(cx, "identity-name", "Bob");
    settings.click(cx, "identity-cancel");
    assert_eq!(config(&git), SIGNED);
    // What was dropped does not come back.
    settings.click(cx, "identity-edit");
    settings.type_in(cx, "identity-email", "alice@example.org");
    settings.click(cx, "identity-save");
    assert_eq!(shown(cx).unwrap(), "Alice Martin <alice@example.org>");
    assert_eq!(config(&git), SIGNED.replace(".com", ".org"));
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
        let demo = fluxio_testkit::real_path(&make_demo(dir));
        settings.appearance = Appearance::Dark;
        settings.session.tabs = vec![demo];
    });
    fixture.click(cx, "setup-next");
    let dark = ("settings-appearance", Appearance::Dark as usize);
    assert!(fixture.label(cx, dark).unwrap().ends_with('✓'));
    assert_eq!(fixture.label(cx, "commit-list"), None);
    fixture.skip(cx);
    assert!(fixture.label(cx, "commit-list").is_some());
    assert_eq!(fixture.settings().session.tabs.len(), 1);
    // The keyboard goes to the repository.
    cx.update_window(fixture.handle, |_, window, cx| {
        window.press("secondary-f", cx)
    })
    .unwrap();
    assert!(fixture.label(cx, "search-bar").is_some());
}

#[gpui_kit::test]
fn without_git_the_screen_helps_and_searches_again(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[], |_, _| {});
    fixture.go_to_git(cx);
    assert!(fixture.label(cx, "setup-no-git").is_some());
    fixture.installed.lock().unwrap().push(APPLE);
    fixture.click(cx, "setup-search-again");
    assert_eq!(fixture.label(cx, "setup-no-git"), None);
    assert!(fixture.label(cx, ("setup-git", 0usize)).is_some());
}

#[gpui_kit::test]
fn each_system_says_how_to_install_git(cx: &mut TestAppContext) {
    for (os, command) in [
        (OperatingSystem::Mac, Some("xcode-select --install")),
        (OperatingSystem::Linux, None),
        (
            OperatingSystem::Windows,
            Some("winget install --id Git.Git -e --source winget"),
        ),
    ] {
        as_if_on(cx, os);
        let fixture = launch(cx, &[], |_, _| {});
        fixture.go_to_git(cx);
        let shown = fixture.label(cx, "setup-install-git");
        assert_eq!(shown.as_deref(), command, "{os:?}");
        if let Some(command) = command {
            fixture.click(cx, "setup-copy-install");
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some(command));
        }
    }
}

#[gpui_kit::test]
fn the_screen_can_be_left_without_git(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[], |_, _| {});
    fixture.skip(cx);
    assert_eq!(fixture.label(cx, "setup"), None);
    assert_eq!(fixture.settings().git, None);
}

#[gpui_kit::test]
fn another_git_can_be_picked_and_other_files_are_refused(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    fixture.go_to_git(cx);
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
    let settings = fixture.settings_window(cx, 2);
    let version = program(Path::new(APPLE)).version;
    choose_in_menu(
        cx,
        settings.0,
        "settings-git",
        &format!("{version} — {APPLE}"),
    );
    assert_eq!(fixture.settings().git, Some(APPLE.into()));
}

const BUNDLED: &str = "/Applications/Fluxio.app/Contents/Resources/git/bin/git";

#[gpui_kit::test]
fn without_git_the_one_of_the_app_is_used(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BUNDLED], |_, _| {});
    fixture.go_to_git(cx);
    assert_eq!(fixture.label(cx, "setup-no-git"), None);
    let text = fixture.label(cx, "setup-text").unwrap();
    assert!(text.contains("nothing to install"), "{text}");
    fixture.skip(cx);
    // A git installed later takes over: nothing was chosen.
    assert_eq!(fixture.settings().git, None);
    cx.update(|cx| assert_eq!(current_git(cx).unwrap().path, Path::new(BUNDLED)));
    fixture.installed.lock().unwrap().insert(0, BREW);
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(current_git(cx).unwrap().path, Path::new(BREW)));
}

#[gpui_kit::test]
fn the_git_of_the_app_is_chosen_in_settings_and_follows_the_app(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW, BUNDLED], |settings, _| settings.welcomed = true);
    let settings = fixture.settings_window(cx, 2);
    let version = program(Path::new(BUNDLED)).version;
    let name = format!("{version}, included in Fluxio");
    let lfs = settings.label(cx, "settings-lfs");
    assert_eq!(lfs.as_deref(), Some("3.8.1, included in Fluxio"));
    choose_in_menu(cx, settings.0, "settings-git", &name);
    assert_eq!(fixture.settings().git, Some(BUNDLED.into()));
    drop(fixture);

    let _moved = launch(cx, &[BREW, BUNDLED], |settings, _| {
        settings.git = Some("/gone/Fluxio.app/Contents/Resources/git/bin/git".into());
    });
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(current_git(cx).unwrap().path, Path::new(BUNDLED)));
}

#[gpui_kit::test]
fn commits_are_signed_with_the_key_chosen_in_settings(cx: &mut TestAppContext) {
    let git = git_with(SIGNED);
    let fixture = launch(cx, &[git.1], |settings, _| settings.welcomed = true);
    let keys = git.0.path().join("keys");
    std::fs::create_dir(&keys).unwrap();
    cx.update(|cx| cx.set_global(SshFolder(keys.clone())));
    let settings = fixture.settings_window(cx, 2);
    let choice = |i: usize| ("settings-signing", i);
    assert_eq!(settings.label(cx, choice(0)).unwrap(), "No ✓");
    assert_eq!(settings.label(cx, "settings-signing-key"), None);
    // Without any key, there is nothing to write yet.
    settings.click(cx, choice(1));
    assert_eq!(config(&git), SIGNED);
    assert!(settings.label(cx, "settings-signing-make").is_some());
    let made = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "alice", "-f"])
        .arg(keys.join("id_test"))
        .status();
    assert!(made.unwrap().success());
    for page in [3usize, 2] {
        settings.click(cx, ("settings-page", page));
    }
    settings.click(cx, choice(1));
    assert_eq!(settings.label(cx, choice(1)).unwrap(), "SSH key ✓");
    let shown = settings.label(cx, "settings-signing-key");
    assert_eq!(shown.unwrap(), "id_test, alice");
    assert_eq!(settings.label(cx, "settings-sign-tags").unwrap(), "off");
    settings.click(cx, "settings-signing-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.unwrap().starts_with("ssh-ed25519 "));
    let written = config(&git);
    for line in ["format = ssh", "id_test.pub", "gpgSign = true"] {
        assert!(written.contains(line), "{line} in {written}");
    }
    settings.click(cx, choice(0));
    assert!(config(&git).contains("gpgSign = false"));
    assert_eq!(settings.label(cx, "settings-signing-copy"), None);
}

/// The command of an AppImage in the folder of the test, never the one of this computer.
fn put_command(fixture: &Fixture, cx: &mut TestAppContext) -> CommandLine {
    let home = fixture.dir.path();
    let command = CommandLine::of_app_image(&home.join("Fluxio-1.1.0.AppImage"), home).unwrap();
    cx.update(|cx| cx.set_global(command.clone()));
    command
}

#[gpui_kit::test]
fn nothing_that_this_computer_cannot_have_is_offered(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    fixture.go_to_computer(cx);
    for id in ["setup-menu", "setup-command"] {
        assert_eq!(fixture.label(cx, id), None, "{id}");
    }
    assert_eq!(
        fixture.label(cx, "settings-editor").as_deref(),
        Some("None found")
    );
}

#[gpui_kit::test]
fn fluxio_enters_the_menu_only_when_asked(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let data = fixture.dir.path().join("data");
    // A file has the place of the folder.
    std::fs::write(&data, "").unwrap();
    let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), &data);
    cx.update(|cx| cx.set_global(menu.clone()));
    fixture.go_to_computer(cx);
    fixture.click(cx, "setup-menu");
    let reason = fixture.label(cx, "setup-menu-failed");
    assert!(reason.is_some_and(|reason| !reason.is_empty()));
    std::fs::remove_file(&data).unwrap();
    assert!(!menu.is_installed());
    fixture.click(cx, "setup-menu");
    assert!(menu.is_installed());
    assert_eq!(fixture.label(cx, "setup-menu-failed"), None);
    assert_eq!(fixture.label(cx, "setup-menu-added").unwrap(), "Added");
}

#[gpui_kit::test]
fn skipping_installs_nothing(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let command = put_command(&fixture, cx);
    let menu = DesktopMenu::new(Path::new("/Fluxio.AppImage"), &fixture.dir.path().join("d"));
    cx.update(|cx| cx.set_global(menu.clone()));
    fixture.skip(cx);
    assert_eq!(command.installed(), Installed::Nothing);
    assert!(!menu.is_installed());
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_command_is_installed_in_place(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let command = put_command(&fixture, cx);
    fixture.go_to_computer(cx);
    let windows = cx.update(|cx| cx.windows().len());
    fixture.click(cx, "setup-command");
    assert_eq!(command.installed(), Installed::ThisApp);
    let done = |cx: &mut TestAppContext| fixture.label(cx, "setup-command-done");
    assert_eq!(done(cx).unwrap(), "Installed");
    assert_eq!(fixture.label(cx, "setup-command"), None);
    assert_eq!(fixture.label(cx, "setup-command-copy"), None);
    assert_eq!(cx.update(|cx| cx.windows().len()), windows);

    // A terminal that looks elsewhere needs a line more.
    *fixture.terminal_path.lock().unwrap() = Some("/usr/bin".into());
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    assert_eq!(done(cx).unwrap(), "Installed");
    fixture.click(cx, "setup-command-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(PROFILE_LINE));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_name_already_taken_is_never_replaced(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let command = put_command(&fixture, cx);
    std::fs::create_dir_all(command.folder()).unwrap();
    std::fs::write(command.link(), "something else").unwrap();
    fixture.go_to_computer(cx);
    fixture.click(cx, "setup-command-again");
    assert_eq!(fixture.label(cx, "setup-command"), None);
    assert_eq!(command.installed(), Installed::Foreign);
    std::fs::remove_file(command.link()).unwrap();
    fixture.click(cx, "setup-command");
    assert_eq!(command.installed(), Installed::ThisApp);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_command_that_cannot_be_written_says_why(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let command = put_command(&fixture, cx);
    // A file has the place of the folder.
    std::fs::write(fixture.dir.path().join(".local"), "").unwrap();
    fixture.go_to_computer(cx);
    fixture.click(cx, "setup-command");
    let reason = fixture.label(cx, "setup-command-failed");
    assert!(reason.is_some_and(|reason| !reason.is_empty()));
    assert_eq!(command.installed(), Installed::Nothing);
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_app_that_will_not_stay_there_installs_no_command(cx: &mut TestAppContext) {
    let fixture = launch(cx, &[BREW], |_, _| {});
    let home = fixture.dir.path();
    let image = Path::new("/Volumes/Fluxio/Fluxio.AppImage");
    let command = CommandLine::of_app_image(image, home).unwrap();
    cx.update(|cx| cx.set_global(command.clone()));
    fixture.go_to_computer(cx);
    assert!(fixture.label(cx, "settings-editor").is_some());
    for id in ["setup-command", "setup-command-done"] {
        assert_eq!(fixture.label(cx, id), None, "{id}");
    }
}
