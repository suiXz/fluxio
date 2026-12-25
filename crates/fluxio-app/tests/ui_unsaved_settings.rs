//! What the windows say when the settings cannot be written.

mod common;

use std::path::{Path, PathBuf};

use common::{make_demo, open_test_window};
use fluxio_app::settings::{Settings, SettingsDir, change_settings};
use fluxio_app::ui::actions::{ZoomIn, bind_keys};
use fluxio_app::ui::settings_window::open_settings;
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

/// A folder for the settings that cannot be made, as long as the file `wall` is there.
fn walled(dir: &Path) -> (PathBuf, PathBuf) {
    let wall = dir.join("wall");
    std::fs::write(&wall, "").unwrap();
    (wall.join("settings"), wall)
}

fn open_workspace(
    cx: &mut TestAppContext,
    settings_dir: &Path,
    repo: Option<PathBuf>,
) -> (AnyWindowHandle, Entity<Workspace>) {
    let dir = settings_dir.to_path_buf();
    cx.update(bind_keys);
    cx.update(|cx| cx.set_global(SettingsDir(dir.clone())));
    let opened = open_test_window(cx, |window, cx| {
        cx.new(|cx| {
            let mut workspace = Workspace::new(dir, window, cx);
            if let Some(repo) = &repo {
                workspace.open_recent(repo, window, cx);
            }
            workspace
        })
    });
    cx.run_until_parked();
    opened
}

/// What the window says of the settings; nothing when all is well.
fn told(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Option<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let line = window.try_find("settings-not-saved")?;
        assert!(line.visible());
        Some(line.label().unwrap().to_owned())
    })
    .unwrap()
}

fn zoom_in(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(ZoomIn), cx)
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_that_cannot_be_saved_are_told_until_they_are(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (settings, wall) = walled(dir.path());
    let (handle, workspace) = open_workspace(cx, &settings, None);
    assert_eq!(told(cx, handle), None);

    zoom_in(cx, handle);
    let line = told(cx, handle).expect("a line about the settings");
    assert!(line.starts_with("Your settings are not saved: "), "{line}");
    let zoom = cx.update(|cx| workspace.read(cx).zoom());
    assert_eq!(zoom, 1.1, "the change is seen all the same");

    std::fs::remove_file(wall).unwrap();
    zoom_in(cx, handle);
    assert_eq!(told(cx, handle), None);
    assert_eq!(Settings::load(&settings).zoom, 1.2);
}

#[gpui_kit::test]
fn a_repository_tells_it_under_its_toolbar(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let (settings, _) = walled(dir.path());
    let (handle, workspace) = open_workspace(cx, &settings, Some(demo));
    cx.update(|cx| assert!(workspace.read(cx).active_repo().is_some()));
    assert!(told(cx, handle).is_some());
    cx.update_window(handle, |_, window, _| {
        let line = window.find("settings-not-saved").bounds();
        assert!(line.top() >= window.find("toolbar").bounds().bottom());
    })
    .unwrap();
}

#[gpui_kit::test]
fn every_window_that_changes_the_settings_tells_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (settings, wall) = walled(dir.path());
    let (main, _) = open_workspace(cx, &settings, None);
    cx.update(open_settings);
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    let window = windows.into_iter().find(|window| *window != main).unwrap();
    assert_eq!(told(cx, window), None);

    zoom_in(cx, main);
    assert!(told(cx, window).is_some());
    std::fs::remove_file(wall).unwrap();
    zoom_in(cx, main);
    assert_eq!(told(cx, window), None);
}

#[gpui_kit::test]
fn a_change_that_changes_nothing_writes_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let kept = cx.update(|cx| change_settings(dir.path(), Settings::zoom_reset, cx));
    assert_eq!(kept, Settings::default());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let kept = cx.update(|cx| change_settings(dir.path(), Settings::zoom_in, cx));
    assert_eq!(Settings::load(dir.path()), kept);
}
