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

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: (&'static str, usize)) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Names of the rows of a list on screen.
fn rows(cx: &mut TestAppContext, handle: AnyWindowHandle, list: &'static str) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        (0..9usize)
            .filter_map(|i| Some(window.try_find((list, i))?.label()?.to_owned()))
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn a_star_puts_a_repository_above_the_recent_ones(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let settings_dir = dir.path().join("settings");
    let paths = ["/gone/a", "/gone/b", "/gone/c"].map(PathBuf::from);
    let (handle, _) = open_welcome(cx, &settings_dir, &paths);
    assert!(rows(cx, handle, "favorite-repo").is_empty());
    click(cx, handle, ("recent-star", 2));
    click(cx, handle, ("recent-star", 0));
    assert_eq!(rows(cx, handle, "favorite-repo"), ["/gone/c", "/gone/a"]);
    assert_eq!(rows(cx, handle, "recent-repo"), ["/gone/b"]);
    cx.update_window(handle, |_, window, _| {
        let missing = window.try_find(("favorite-missing", 0usize));
        assert!(missing.is_some(), "it stays, and says it is not found");
    })
    .unwrap();

    click(cx, handle, ("favorite-down", 0));
    assert_eq!(rows(cx, handle, "favorite-repo"), ["/gone/a", "/gone/c"]);
    click(cx, handle, ("favorite-up", 1));
    assert_eq!(rows(cx, handle, "favorite-repo"), ["/gone/c", "/gone/a"]);
    let saved = Settings::load(&settings_dir).favorites;
    assert_eq!(saved, ["/gone/c", "/gone/a"].map(PathBuf::from));

    click(cx, handle, ("favorite-star", 0));
    assert_eq!(rows(cx, handle, "favorite-repo"), ["/gone/a"]);
    assert_eq!(rows(cx, handle, "recent-repo"), ["/gone/b", "/gone/c"]);
}

#[gpui_kit::test]
fn a_favorite_is_dragged_to_its_place(cx: &mut TestAppContext) {
    use gpui_kit::MouseButton;
    use gpui_kit::test::TestEventExt;
    let dir = tempfile::tempdir().unwrap();
    let settings_dir = dir.path().join("settings");
    let paths = ["/gone/a", "/gone/b", "/gone/c"].map(PathBuf::from);
    let mut settings = Settings::default();
    paths.iter().for_each(|path| settings.add_favorite(path));
    settings.save(&settings_dir).unwrap();
    let (handle, _) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings_dir.clone(), window, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let from = window.find(("favorite-repo", 0usize)).bounds().center();
        let to = window.find(("favorite-repo", 2usize)).bounds().center();
        window.pointer_move(from, None, cx);
        window.pointer_down(from, MouseButton::Left, cx);
        for place in [from + (to - from) * 0.5, to] {
            window.pointer_move(place, Some(MouseButton::Left), cx);
            window.render_frame(cx);
        }
        window.pointer_up(to, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let moved = ["/gone/b", "/gone/c", "/gone/a"];
    assert_eq!(rows(cx, handle, "favorite-repo"), moved);
}

#[gpui_kit::test]
fn the_search_filters_the_favorites_too(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let settings_dir = dir.path().join("settings");
    let paths = ["/gone/site", "/gone/api", "/gone/site-old"].map(PathBuf::from);
    let (handle, _) = open_welcome(cx, &settings_dir, &paths);
    click(cx, handle, ("recent-star", 0));
    click(cx, handle, ("recent-star", 1));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("welcome-search", cx);
        window.input("SITE", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(rows(cx, handle, "favorite-repo"), ["/gone/site"]);
    assert_eq!(rows(cx, handle, "recent-repo"), ["/gone/site-old"]);
    assert!(rows(cx, handle, "favorite-down").is_empty());
}
