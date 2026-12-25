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

/// What every test window needs, before it opens.
pub fn set_up(cx: &mut App) {
    gpui_kit::init(cx);
    without_git(cx);
    // A watcher reports from a thread of its own, which the test scheduler refuses.
    cx.set_global(fluxio_app::ui::workspace::Unwatched);
}

/// Opens a 1200×800 test window with GPUI Kit initialized and the dark theme applied.
pub fn open_test_window<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        set_up(cx);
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

/// Opens the menu of a button, then chooses an entry.
pub fn choose_in_menu(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    menu: &'static str,
    entry: &str,
) {
    use gpui_kit::MouseButton;
    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(menu, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label(entry).bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Lets the views run the git of this computer.
pub fn with_git(cx: &mut App) {
    use fluxio_git::programs::{GitProgram, GitPrograms};
    cx.set_global(fluxio_app::git_choice::GitSearch {
        find: std::sync::Arc::new(|_| GitPrograms {
            programs: vec![GitProgram {
                path: "git".into(),
                version: "test".into(),
            }],
            ..Default::default()
        }),
        check: std::sync::Arc::new(|_| None),
    });
}

/// Gives the window another size, seen from the next frame on.
pub fn resize(cx: &mut TestAppContext, handle: AnyWindowHandle, width: f32, height: f32) {
    let size = size(px(width), px(height));
    cx.simulate_window_resize(handle, size);
    cx.run_until_parked();
    let now = cx.update_window(handle, |_, window, _| window.viewport_size());
    assert_eq!(now.unwrap(), size);
}
