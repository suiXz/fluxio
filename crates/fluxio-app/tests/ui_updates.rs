mod common;

use std::path::PathBuf;

use common::{make_demo, menu_items, open_test_window, with_git};
use fluxio_app::settings::{Settings, SettingsDir};
use fluxio_app::ui::actions::{
    CheckForUpdates, OpenSettings, bind_keys, install_menus, register_app_actions,
};
use fluxio_app::ui::update_card;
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

fn open(cx: &mut TestAppContext, installed: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(app_image(&dir), "old").unwrap();
    let settings = dir.path().join("settings");
    Settings::default().save(&settings).unwrap();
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

    fn installed(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.dir.path()).unwrap().flatten();
        let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.filter(|name| name.ends_with("AppImage")).collect();
        names.sort();
        names
    }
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
    f.check(cx);
    f.click(cx, "update-start");
    f.in_window(cx, |window, cx| {
        let view = f.workspace.read(cx).active_repo().unwrap().clone();
        view.update(cx, |view, cx| {
            view.run_action(GitAction::PruneWorktrees, cx)
        });
        window.click("update-restart", cx);
    });
    assert_eq!(f.title(cx).unwrap(), "Git is still working");
    let reopens = |cx: &mut TestAppContext| cx.update(|cx| updates(cx).unwrap().read(cx).reopens());
    assert!(!reopens(cx));
    f.click(cx, "update-wait");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(reopens(cx));
}
