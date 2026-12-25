mod common;

use std::path::{Path, PathBuf};

use common::{make_demo, open_test_window};
use fluxio_app::settings::Settings;
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};

/// Saves `recent` as the recent list, then opens a workspace on the welcome screen.
fn open_welcome(
    cx: &mut TestAppContext,
    settings_dir: &Path,
    recent: &[PathBuf],
) -> (AnyWindowHandle, Entity<Workspace>) {
    let mut settings = Settings::default();
    for path in recent.iter().rev() {
        settings.remember(path);
    }
    settings.save(settings_dir).unwrap();
    cx.update(fluxio_app::ui::actions::bind_keys);
    let dir = settings_dir.to_path_buf();
    let opened = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(dir, window, cx))
    });
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn welcome_lists_recent_repositories(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    let settings_dir = dir.path().join("settings");
    let (handle, _) = open_welcome(
        cx,
        &settings_dir,
        &[demo.clone(), "/nonexistent/repo".into()],
    );
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("welcome").visible());
        assert!(window.find("logo").visible());
        assert_eq!(
            window.find(("recent-repo", 0usize)).label(),
            Some(demo.to_str().unwrap())
        );
        assert!(window.find(("recent-missing", 1usize)).visible());
        assert!(window.try_find(("recent-missing", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_a_recent_repository_opens_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    let settings_dir = dir.path().join("settings");
    let (handle, _) = open_welcome(cx, &settings_dir, std::slice::from_ref(&demo));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("recent-repo", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("commit-list").visible());
        assert!(window.try_find("welcome").is_none());
    })
    .unwrap();
    assert_eq!(Settings::load(&settings_dir).recent[0], demo);
}

#[gpui_kit::test]
fn forgetting_a_missing_repository_removes_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    let settings_dir = dir.path().join("settings");
    let missing = PathBuf::from("/nonexistent/repo");
    let (handle, _) = open_welcome(cx, &settings_dir, &[demo.clone(), missing]);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("recent-forget", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(Settings::load(&settings_dir).recent, vec![demo]);
}

#[gpui_kit::test]
fn opening_a_subfolder_remembers_the_repository_root(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = fluxio_testkit::real_path(&make_demo(dir.path()));
    let sub = demo.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let settings_dir = dir.path().join("settings");
    let (handle, workspace) = open_welcome(cx, &settings_dir, &[]);
    cx.update_window(handle, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_recent(&sub, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(Settings::load(&settings_dir).recent, vec![demo]);
}

#[gpui_kit::test]
fn a_folder_that_is_no_longer_a_repository_can_be_removed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("plain")).unwrap();
    let plain = fluxio_testkit::real_path(&dir.path().join("plain"));
    let settings_dir = dir.path().join("settings");
    let (handle, _) = open_welcome(cx, &settings_dir, std::slice::from_ref(&plain));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("recent-forget", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(Settings::load(&settings_dir).recent.is_empty());
}
