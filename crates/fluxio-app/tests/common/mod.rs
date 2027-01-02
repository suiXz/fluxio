#![allow(dead_code, unused_imports)]

pub mod apps;
pub mod vault;

use std::path::{Path, PathBuf};

pub use fluxio_testkit::{git, make_demo};
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Decorations, Entity, OperatingSystem, PlatformInfo,
    PlatformTarget, Render, TestAppContext, Tiling, Window, px, size,
};

/// The systems Fluxio is made for.
pub const SYSTEMS: [OperatingSystem; 3] = [
    OperatingSystem::Mac,
    OperatingSystem::Linux,
    OperatingSystem::Windows,
];

/// The next windows open as if on another system: every computer checks the keys of the three.
pub fn as_if_on(cx: &mut TestAppContext, os: OperatingSystem) {
    let target = PlatformTarget::Native;
    cx.set_platform_info(PlatformInfo { os, target });
    cx.update(|cx| cx.clear_key_bindings());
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
    });
    // As `gpui_kit::open_window` does, but at once: it would come up on a later turn.
    let mut content = None;
    let window = cx.open_window(size(px(1200.), px(800.)), |window, cx| {
        let view = build(window, cx);
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window.into(), content.expect("the content is built"))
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
            lfs: None,
            programs: vec![GitProgram {
                path: "git".into(),
                version: "test".into(),
            }],
            ..Default::default()
        }),
        check: std::sync::Arc::new(|_| None),
    });
}

/// As on a Linux desktop that draws no title bar.
pub fn without_title_bar(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    let tiling = Tiling::default();
    cx.simulate_window_decorations_change(handle, Decorations::Client { tiling });
    cx.run_until_parked();
}

/// Gives the window another size, seen from the next frame on.
pub fn resize(cx: &mut TestAppContext, handle: AnyWindowHandle, width: f32, height: f32) {
    let size = size(px(width), px(height));
    cx.simulate_window_resize(handle, size);
    cx.run_until_parked();
    let now = cx.update_window(handle, |_, window, _| window.viewport_size());
    assert_eq!(now.unwrap(), size);
}

/// Turns the repository into a clone of itself whose old files are still in the folder given back.
pub fn leave_old_files(root: &Path) -> PathBuf {
    let server = root.with_file_name("server");
    std::fs::rename(root, &server).unwrap();
    git(&server, &["config", "uploadpack.allowFilter", "true"]);
    let (from, to) = (server.to_str().unwrap(), root.to_str().unwrap());
    let args = ["clone", "-q", "--no-local", "--filter=blob:none", from, to];
    git(&server, &args);
    server
}

/// Terminals run a plain shell, which reads no file of this computer.
pub fn with_plain_shell(cx: &mut App) {
    let command: &[&str] = match cfg!(windows) {
        true => &["cmd.exe", "/D", "/K", "prompt $$ "],
        false => &["/bin/sh"],
    };
    let env = [("PS1", "$ "), ("LC_ALL", "C.UTF-8")];
    cx.set_global(fluxio_app::ui::terminal_view::TestShell {
        command: command.iter().map(Into::into).collect(),
        env: env.map(|(name, value)| (name.into(), value.into())).into(),
    });
}

/// Draws the window until something is true: a shell takes the time it needs.
#[track_caller]
pub fn wait_for(cx: &mut TestAppContext, handle: AnyWindowHandle, is_there: impl Fn(&App) -> bool) {
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        if cx.update(|cx| is_there(cx)) {
            return;
        }
        assert!(std::time::Instant::now() < limit, "it never came");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
