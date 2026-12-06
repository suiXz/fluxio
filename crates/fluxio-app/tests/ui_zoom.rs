mod common;

use std::path::Path;

use common::{make_demo, open_test_window};
use fluxio_app::settings::{Settings, WheelZoom};
use fluxio_app::ui::actions::{ZoomOut, ZoomReset};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

fn open_workspace(
    cx: &mut TestAppContext,
    settings_dir: &Path,
    repo: Option<&Path>,
) -> (AnyWindowHandle, Entity<Workspace>) {
    cx.update(fluxio_app::ui::actions::bind_keys);
    let (dir, repo) = (settings_dir.to_path_buf(), repo.map(Path::to_path_buf));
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

fn zoom(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> f32 {
    cx.update(|cx| workspace.read(cx).zoom())
}

#[gpui_kit::test]
fn zoom_actions_work_on_the_welcome_screen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, workspace) = open_workspace(cx, dir.path(), None);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(ZoomOut), cx)
    })
    .unwrap();
    assert_eq!(zoom(cx, &workspace), 0.9);
    assert_eq!(Settings::load(dir.path()).zoom, 0.9);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(ZoomReset), cx)
    })
    .unwrap();
    assert_eq!(zoom(cx, &workspace), 1.0);
}

#[gpui_kit::test]
fn zoom_keys_work_in_a_repository_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_workspace(cx, &settings, Some(&demo));
    cx.update_window(handle, |_, window, cx| window.press("cmd-=", cx))
        .unwrap();
    assert_eq!(zoom(cx, &workspace), 1.1);
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd--", cx);
        window.press("cmd--", cx);
    })
    .unwrap();
    assert_eq!(zoom(cx, &workspace), 0.9);
    cx.update_window(handle, |_, window, cx| window.press("cmd-à", cx))
        .unwrap();
    assert_eq!(zoom(cx, &workspace), 1.0);
    assert_eq!(Settings::load(&settings).zoom, 1.0);
}

#[test]
fn wheel_distance_becomes_zoom_steps() {
    let mut wheel = WheelZoom::default();
    assert_eq!(wheel.feed(15.0), 0);
    assert_eq!(wheel.feed(30.0), 1);
    assert_eq!(wheel.feed(-50.0), -1);
    assert_eq!(wheel.feed(-35.0), -1);
    assert_eq!(wheel.feed(0.0), 0);
}
