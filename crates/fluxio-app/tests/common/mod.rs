#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, Render, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
};

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/make-demo-repo.sh"
);

/// Builds the demo repository under `parent/fixture` and returns `parent/fixture/demo`.
pub fn make_demo(parent: &Path) -> PathBuf {
    let target = parent.join("fixture");
    let status = Command::new("bash")
        .arg(SCRIPT)
        .arg(&target)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("run demo script");
    assert!(status.success(), "demo script failed");
    target.join("demo")
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

/// Finds no git program: a real search would run the profile of the user's shell.
pub fn without_git(cx: &mut App) {
    cx.set_global(fluxio_app::git_choice::GitSearch {
        find: std::sync::Arc::new(|_| Default::default()),
        check: std::sync::Arc::new(|_| None),
    });
}

/// Opens a 1200×800 test window with GPUI Kit initialized and the dark theme applied.
pub fn open_test_window<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        without_git(cx);
        fluxio_app::ui::theme::apply_dark(cx);
        let bounds = Bounds {
            origin: Point::default(),
            size: size(px(1200.), px(800.)),
        };
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            build,
        )
        .expect("open test window")
    })
}

/// Opens a `RepoView` on `repo` in a test window; settings go to `settings_dir`.
pub fn open_repo(
    cx: &mut TestAppContext,
    reader: std::sync::Arc<dyn fluxio_core::RepositoryReader>,
    repo: &Path,
    settings_dir: &Path,
) -> (AnyWindowHandle, Entity<fluxio_app::ui::repo_view::RepoView>) {
    let (repo, settings_dir) = (repo.to_path_buf(), settings_dir.to_path_buf());
    cx.update(fluxio_app::ui::actions::bind_keys);
    let global_dir = fluxio_app::settings::SettingsDir(settings_dir.clone());
    cx.update(|cx| cx.set_global(global_dir));
    let opened = open_test_window(cx, |window, cx| {
        cx.new(|cx| {
            fluxio_app::ui::repo_view::RepoView::new(reader, repo, &settings_dir, window, cx)
        })
    });
    cx.run_until_parked();
    opened
}

/// Builds the demo repository in a fresh temp dir and opens it.
pub fn open_demo(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    PathBuf,
    AnyWindowHandle,
    Entity<fluxio_app::ui::repo_view::RepoView>,
) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    let (handle, view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    (dir, demo, handle, view)
}

/// Names of the application menus, in order.
pub fn menu_names(cx: &App) -> Vec<String> {
    cx.get_menus()
        .unwrap_or_default()
        .iter()
        .map(|menu| menu.name.to_string())
        .collect()
}

/// Action items of the application menu named `menu`.
pub fn menu_items(cx: &App, menu: &str) -> Vec<String> {
    cx.get_menus()
        .unwrap_or_default()
        .into_iter()
        .filter(|owned| owned.name == menu)
        .flat_map(|owned| owned.items)
        .filter_map(|item| match item {
            gpui_kit::OwnedMenuItem::Action { name, .. } => Some(name),
            _ => None,
        })
        .collect()
}
