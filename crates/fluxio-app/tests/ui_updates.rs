mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{make_demo, menu_items, open_test_window, with_git};
use fluxio_app::settings::{Settings, SettingsDir, UpdateMode};
use fluxio_app::ui::actions::{
    CheckForUpdates, OpenAbout, OpenSettings, bind_keys, install_menus, register_app_actions,
};
use fluxio_app::ui::update_card;
use fluxio_app::ui::update_pill::last_search;
use fluxio_app::ui::workspace::Workspace;
use fluxio_app::updates::{Place, Step, updates};
use fluxio_git::actions::GitAction;
use fluxio_testkit::FileServer;
use fluxio_update::signature::{PrivateKey, PublicKey};
use fluxio_update::{Installation, Release, Source, Version, download};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

const SYSTEM: &str = "test-system";
const FILE: &str = "/download/v1.1.0/Fluxio-1.1.0.AppImage";
const NEWS: &str = "/latest/download/update.json";

/// Fluxio 1.0.0 in a window, and version 1.1.0 on a server.
struct Fixture {
    dir: tempfile::TempDir,
    server: FileServer,
    key: PrivateKey,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

fn app_image(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("Fluxio-1.0.0.AppImage")
}

/// Where each step waits for a click.
fn open(cx: &mut TestAppContext, installed: bool) -> Fixture {
    open_with(cx, installed, UpdateMode::Tell)
}

fn open_with(cx: &mut TestAppContext, installed: bool, updates: UpdateMode) -> Fixture {
    let chosen = Settings {
        updates,
        welcomed: true,
        ..Settings::default()
    };
    open_as(cx, installed, chosen)
}

fn open_as(cx: &mut TestAppContext, installed: bool, chosen: Settings) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(app_image(&dir), "old").unwrap();
    let settings = dir.path().join("settings");
    chosen.save(&settings).unwrap();
    let server = FileServer::start();
    let key = PrivateKey::read(&PrivateKey::make().unwrap()).unwrap();
    let source = Source::new(server.address(), PublicKey::read(&key.public()).unwrap());
    let place = Place {
        source: Some(source),
        installation: installed.then(|| Installation::AppImage(app_image(&dir))),
        system: SYSTEM.into(),
        downloads: dir.path().join("downloads"),
        now: Version(1, 0, 0),
    };
    // The server answers from a thread of its own.
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(SettingsDir(settings.clone()));
        bind_keys(cx);
        register_app_actions(cx);
        update_card::start(place, cx);
        install_menus(cx);
    });
    let (window, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let fixture = Fixture {
        dir,
        server,
        key,
        window,
        workspace,
    };
    fixture.publish(Version(1, 1, 0));
    fixture
}

impl Fixture {
    fn publish(&self, version: Version) {
        let file = self.dir.path().join("Fluxio-1.1.0.AppImage");
        std::fs::write(&file, "new").unwrap();
        let files = [(SYSTEM.to_owned(), download::describe(&file).unwrap())];
        std::fs::remove_file(&file).unwrap();
        let notes = "### Added\n\n- **Faster**. Much.\n";
        let release = Release::new(version, notes.into(), files.into());
        self.server.put(NEWS, release.write(&self.key).as_bytes());
        self.server.put(FILE, b"new");
    }

    fn check(&self, cx: &mut TestAppContext) {
        cx.update(|cx| cx.dispatch_action(&CheckForUpdates));
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        self.in_window(cx, |window, cx| window.click(id, cx));
        cx.run_until_parked();
    }

    fn title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, "update-title")
    }

    fn label(&self, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
        self.in_window(cx, |window, _| {
            let found = window.try_find(id)?;
            found.label().map(ToString::to_string)
        })
    }

    fn in_window<T>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> T,
    ) -> T {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        })
        .unwrap()
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings();
        change(&mut settings);
        settings.save(&self.dir.path().join("settings")).unwrap();
    }

    fn installed(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.dir.path()).unwrap().flatten();
        let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.filter(|name| name.ends_with("AppImage")).collect();
        names.sort();
        names
    }
}

/// Lets this time pass, as when Fluxio stays open.
fn wait(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

/// What Fluxio does every hour; an hour of a blinking caret would be long to draw.
fn look_again(cx: &mut TestAppContext) {
    let updates = cx.update(|cx| updates(cx).unwrap());
    updates.update(cx, |updates, cx| updates.look_daily(cx));
    cx.run_until_parked();
}

fn step(cx: &mut TestAppContext) -> Step {
    cx.update(|cx| updates(cx).unwrap().read(cx).step().clone())
}

#[gpui_kit::test]
fn a_new_version_is_told_then_installed_when_fluxio_quits(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
    let text = f.label(cx, "update-text").unwrap();
    assert!(text.starts_with("You have 1.0.0."), "{text}");
    assert_eq!(f.label(cx, "update-news").unwrap(), "Faster");
    assert_eq!(f.server.asked(), [NEWS], "nothing comes before a click");

    f.click(cx, "update-start");
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is ready");
    assert!(
        cx.update(|cx| menu_items(cx, "Fluxio"))
            .contains(&"Restart for 1.1.0…".into())
    );
    f.click(cx, "update-close");
    assert_eq!(f.title(cx), None);
    assert_eq!(f.label(cx, "update-ask"), None, "the card has asked");
    assert!(f.installed().contains(&"Fluxio-1.0.0.AppImage".into()));

    cx.quit();
    assert_eq!(f.installed(), ["Fluxio-1.1.0.AppImage"]);
}

#[gpui_kit::test]
fn the_last_version_has_nothing_to_install(cx: &mut TestAppContext) {
    let f = open(cx, true);
    for version in [Version(1, 0, 0), Version(0, 9, 0)] {
        f.publish(version);
        f.check(cx);
        assert_eq!(f.title(cx).unwrap(), "Fluxio is up to date");
        f.click(cx, "update-close");
    }
}

#[gpui_kit::test]
fn a_server_that_does_not_answer_can_be_tried_again(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.server.remove(NEWS);
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "GitHub does not answer");
    f.publish(Version(1, 1, 0));
    f.click(cx, "update-again");
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
}

#[gpui_kit::test]
fn another_file_is_refused_and_the_version_stays(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    f.server.put(FILE, b"bad");
    f.click(cx, "update-start");
    assert_eq!(f.title(cx).unwrap(), "The update was refused");
    f.server.put(FILE, b"new");
    f.click(cx, "update-again");
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is ready");
}

#[gpui_kit::test]
fn a_download_can_be_stopped_and_started_again(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    let updates = cx.update(|cx| updates(cx).unwrap());
    updates.update(cx, |updates, cx| {
        updates.download(cx);
        updates.stop_download(cx);
    });
    cx.run_until_parked();
    assert!(matches!(step(cx), Step::Found(..)));
    f.click(cx, "update-start");
    assert!(matches!(step(cx), Step::Ready(..)));
    updates.update(cx, |updates, cx| updates.stop_download(cx));
    assert!(matches!(step(cx), Step::Ready(..)), "it is too late");
}

#[gpui_kit::test]
fn who_builds_fluxio_is_sent_to_the_sources(cx: &mut TestAppContext) {
    let f = open(cx, false);
    f.check(cx);
    assert!(f.label(cx, "update-text").unwrap().contains("make install"));
    f.click(cx, "update-page");
    let page = "https://github.com/suiXz/fluxio/releases/tag/v1.1.0";
    assert_eq!(cx.opened_url().unwrap(), page);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_protected_folder_asks_for_a_download_by_hand(cx: &mut TestAppContext) {
    let f = open(cx, true);
    let gone = f.dir.path().join("missing");
    let place = |place: Place| Place {
        installation: Some(Installation::AppImage(gone.join("Fluxio.AppImage"))),
        ..place
    };
    let source = Source::new(
        f.server.address(),
        PublicKey::read(&f.key.public()).unwrap(),
    );
    let now = Place {
        source: Some(source),
        installation: None,
        system: SYSTEM.into(),
        downloads: f.dir.path().join("downloads"),
        now: Version(1, 0, 0),
    };
    cx.update(|cx| update_card::start(place(now), cx));
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Install 1.1.0 by hand");
}

#[gpui_kit::test]
fn a_build_without_a_key_says_so(cx: &mut TestAppContext) {
    let f = open(cx, true);
    let place = Place {
        source: None,
        installation: None,
        system: SYSTEM.into(),
        downloads: f.dir.path().join("downloads"),
        now: Version(1, 0, 0),
    };
    cx.update(|cx| update_card::start(place, cx));
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Updates cannot be checked");
    assert_eq!(f.server.asked(), Vec::<String>::new());
}

#[gpui_kit::test]
fn escape_closes_the_card_and_another_window_brings_it_back(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    f.in_window(cx, |window, cx| window.press("escape", cx));
    cx.run_until_parked();
    assert_eq!(f.title(cx), None);
    cx.update(|cx| cx.dispatch_action(&OpenSettings));
    cx.run_until_parked();
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
}

#[gpui_kit::test]
fn restarting_quits_and_leaves_nothing_on_screen(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    f.click(cx, "update-start");
    f.click(cx, "update-restart");
    assert_eq!(f.title(cx), None);
    assert!(cx.update(|cx| updates(cx).unwrap().read(cx).reopens()));
}

#[gpui_kit::test]
fn a_restart_waits_for_git(cx: &mut TestAppContext) {
    let f = open(cx, true);
    cx.update(with_git);
    let demo = make_demo(f.dir.path());
    f.in_window(cx, |window, cx| {
        f.workspace.update(cx, |workspace, cx| {
            workspace.open_repo(&demo, window, cx).unwrap();
        });
    });
    cx.run_until_parked();
    // As when Fluxio asks by itself: the card opens only to say that git works.
    f.change_settings(|settings| settings.updates = UpdateMode::Automatic);
    look_again(cx);
    f.in_window(cx, |window, cx| {
        let view = f.workspace.read(cx).active_repo().unwrap().clone();
        view.update(cx, |view, cx| {
            view.run_action(GitAction::PruneWorktrees, cx)
        });
        window.click("update-ask-restart", cx);
    });
    cx.run_until_parked();
    assert_eq!(f.title(cx).unwrap(), "Git is still working");
    let reopens = |cx: &mut TestAppContext| cx.update(|cx| updates(cx).unwrap().read(cx).reopens());
    assert!(!reopens(cx));
    f.click(cx, "update-wait");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(reopens(cx));
}

#[gpui_kit::test]
fn fluxio_looks_once_a_day_and_only_tells(cx: &mut TestAppContext) {
    let f = open(cx, true);
    wait(cx, 30);
    assert_eq!(f.server.asked(), [NEWS]);
    assert_eq!(f.title(cx), None, "no card opens by itself");
    assert_eq!(f.label(cx, "update-pill").unwrap(), "Fluxio 1.1.0");
    look_again(cx);
    assert_eq!(f.server.asked(), [NEWS]);

    f.change_settings(|settings| *settings.update_checked.as_mut().unwrap() -= 24 * 60 * 60);
    look_again(cx);
    assert_eq!(f.server.asked(), [NEWS, NEWS]);
    f.click(cx, "update-pill");
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
    assert_eq!(f.server.asked().len(), 2, "it is known already");
}

#[gpui_kit::test]
fn a_version_comes_by_itself_then_fluxio_asks_to_restart(cx: &mut TestAppContext) {
    let f = open_with(cx, true, UpdateMode::default());
    assert_eq!(f.settings().updates, UpdateMode::Automatic);
    wait(cx, 30);
    assert_eq!(f.title(cx), None, "the question does not stop the work");
    assert_eq!(f.label(cx, "update-ask").unwrap(), "Fluxio 1.1.0 is ready");
    let reopens = |cx: &mut TestAppContext| cx.update(|cx| updates(cx).unwrap().read(cx).reopens());
    assert!(!reopens(cx));
    f.click(cx, "update-ask-restart");
    assert!(reopens(cx));
    assert_eq!(f.label(cx, "update-ask"), None);
    assert_eq!(f.title(cx), None);
}

#[gpui_kit::test]
fn an_update_put_off_waits_for_the_end_of_fluxio(cx: &mut TestAppContext) {
    let f = open_with(cx, true, UpdateMode::Automatic);
    wait(cx, 30);
    f.click(cx, "update-ask-later");
    assert_eq!(f.label(cx, "update-ask"), None);
    look_again(cx);
    assert_eq!(f.label(cx, "update-ask"), None, "it asks once");
    assert_eq!(f.label(cx, "update-pill").unwrap(), "Restart for 1.1.0");
    assert!(f.installed().contains(&"Fluxio-1.0.0.AppImage".into()));
    cx.quit();
    assert_eq!(f.installed(), ["Fluxio-1.1.0.AppImage"]);
}

#[gpui_kit::test]
fn on_demand_never_connects_by_itself(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.change_settings(|settings| settings.updates = UpdateMode::Manual);
    wait(cx, 30);
    look_again(cx);
    assert_eq!(f.server.asked(), Vec::<String>::new());
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
}

#[gpui_kit::test]
fn the_first_launch_waits_for_the_choice_before_it_connects(cx: &mut TestAppContext) {
    for (choice, asks) in [(None, true), (Some(UpdateMode::Manual), false)] {
        let f = open_as(cx, true, Settings::default());
        let workspace = f.workspace.clone();
        f.in_window(cx, |window, cx| {
            workspace.update(cx, |workspace, cx| workspace.start_setup(window, cx));
        });
        wait(cx, 30);
        look_again(cx);
        assert_eq!(f.server.asked(), Vec::<String>::new());
        f.click(cx, "setup-skip");
        f.click(cx, "setup-back");
        if let Some(mode) = choice {
            f.in_window(cx, |window, cx| {
                window.click(("settings-updates", mode as usize), cx)
            });
            cx.run_until_parked();
            assert_eq!(f.settings().updates, mode);
        }
        f.click(cx, "setup-next");
        assert_eq!(f.server.asked(), Vec::<String>::new());
        f.click(cx, "setup-later");
        assert_eq!(!f.server.asked().is_empty(), asks);
    }
}

#[gpui_kit::test]
fn without_a_network_nothing_is_said_and_fluxio_looks_again(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.server.remove(NEWS);
    wait(cx, 30);
    assert_eq!(step(cx), Step::Idle);
    assert_eq!(f.settings().update_checked, None);
    f.publish(Version(1, 1, 0));
    look_again(cx);
    assert!(matches!(step(cx), Step::Found(..)));
}

#[gpui_kit::test]
fn a_skipped_version_comes_back_only_when_asked_for(cx: &mut TestAppContext) {
    let f = open(cx, true);
    f.check(cx);
    f.click(cx, "update-skip");
    assert_eq!(f.title(cx), None);
    assert_eq!(f.label(cx, "update-pill"), None);
    f.change_settings(|settings| settings.update_checked = None);
    look_again(cx);
    assert_eq!(f.server.asked().len(), 2);
    assert_eq!(f.label(cx, "update-pill"), None);
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");

    f.publish(Version(1, 2, 0));
    f.click(cx, "update-close");
    f.change_settings(|settings| settings.update_checked = None);
    look_again(cx);
    assert_eq!(f.label(cx, "update-pill").unwrap(), "Fluxio 1.2.0");
}

#[gpui_kit::test]
fn the_new_version_says_once_that_it_is_there(cx: &mut TestAppContext) {
    let f = open(cx, true);
    let message = "update-installed";
    assert_eq!(f.label(cx, message), None, "nothing ran before");
    assert_eq!(f.settings().last_version.unwrap(), "1.0.0");
    let place = |now| Place {
        source: None,
        installation: None,
        system: SYSTEM.into(),
        downloads: f.dir.path().join("downloads"),
        now,
    };
    cx.update(|cx| update_card::start(place(Version(1, 1, 0)), cx));
    assert_eq!(f.label(cx, message).unwrap(), "Fluxio 1.1.0 is installed");
    f.click(cx, "update-installed-news");
    let page = "https://github.com/suiXz/fluxio/releases/tag/v1.1.0";
    assert_eq!(cx.opened_url().unwrap(), page);
    assert_eq!(f.label(cx, message), None);
    cx.update(|cx| update_card::start(place(Version(1, 1, 0)), cx));
    assert_eq!(f.label(cx, message), None);
}

#[gpui_kit::test]
fn the_settings_choose_who_looks(cx: &mut TestAppContext) {
    let mut f = open(cx, true);
    f.check(cx);
    f.click(cx, "update-close");
    cx.update(|cx| cx.dispatch_action(&OpenSettings));
    cx.run_until_parked();
    f.window = other_window(cx, f.window);
    f.in_window(cx, |window, cx| {
        window.click(("settings-updates", 0usize), cx)
    });
    cx.run_until_parked();
    assert_eq!(f.settings().updates, UpdateMode::Automatic);
    assert!(matches!(step(cx), Step::Ready(..)), "what was found comes");
}

#[gpui_kit::test]
fn who_never_chose_gets_the_new_way(cx: &mut TestAppContext) {
    let f = open(cx, true);
    let place = |now| Place {
        source: None,
        installation: None,
        system: SYSTEM.into(),
        downloads: f.dir.path().join("downloads"),
        now,
    };
    for (last, before, after) in [
        ("1.0.0", UpdateMode::Tell, UpdateMode::Automatic),
        ("1.0.0", UpdateMode::Manual, UpdateMode::Manual),
        ("1.0.1", UpdateMode::Tell, UpdateMode::Automatic),
        ("1.1.0", UpdateMode::Tell, UpdateMode::Tell),
    ] {
        f.change_settings(|settings| {
            settings.last_version = Some(last.into());
            settings.updates = before;
        });
        cx.update(|cx| update_card::start(place(Version(1, 2, 0)), cx));
        assert_eq!(f.settings().updates, after, "{last} {before:?}");
    }
}

/// The one that has just opened beside the tabs.
fn other_window(cx: &mut TestAppContext, main: AnyWindowHandle) -> AnyWindowHandle {
    let windows = cx.update(|cx| cx.windows());
    windows.into_iter().find(|w| *w != main).unwrap()
}

#[gpui_kit::test]
fn the_settings_look_for_a_version_and_say_what_they_found(cx: &mut TestAppContext) {
    let mut f = open(cx, true);
    f.publish(Version(1, 0, 0));
    f.change_settings(|settings| settings.update_checked = Some(0));
    cx.update(|cx| cx.dispatch_action(&OpenSettings));
    cx.run_until_parked();
    let main = f.window;
    f.window = other_window(cx, main);
    let said = |cx: &mut TestAppContext| cx.update(|cx| last_search(cx).unwrap().to_string());
    assert!(!said(cx).contains("up to date"));

    f.click(cx, "settings-check");
    assert_eq!(f.server.asked(), [NEWS]);
    assert!(said(cx).starts_with("Fluxio is up to date · Last check:"));
    assert!(f.settings().update_checked.unwrap() > 0);

    f.server.remove(NEWS);
    f.click(cx, "settings-check");
    assert_eq!(said(cx), "GitHub does not answer");

    f.publish(Version(1, 1, 0));
    f.click(cx, "settings-check");
    assert_eq!(said(cx), "Fluxio 1.1.0 is available");
    f.click(cx, "settings-check");
    f.window = main;
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
}

#[gpui_kit::test]
fn the_about_window_looks_for_a_version(cx: &mut TestAppContext) {
    let mut f = open(cx, true);
    cx.update(|cx| cx.dispatch_action(&OpenAbout));
    cx.run_until_parked();
    let main = f.window;
    f.window = other_window(cx, main);
    // As on a real screen: a click is in the window in use.
    f.in_window(cx, |window, _| window.activate_window());
    cx.run_until_parked();
    f.click(cx, "about-update");
    f.window = main;
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is available");
}

#[gpui_kit::test]
fn a_version_asked_for_comes_too_when_all_are_wanted(cx: &mut TestAppContext) {
    let f = open_with(cx, true, UpdateMode::Automatic);
    f.check(cx);
    assert_eq!(f.title(cx).unwrap(), "Fluxio 1.1.0 is ready");
}
