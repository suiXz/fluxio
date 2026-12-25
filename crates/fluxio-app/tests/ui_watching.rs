mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{git, make_demo, open_test_window};
use fluxio_app::ui::workspace::{Unwatched, Workspace};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext, Window};

/// Opens the demo repository in a window that watches it for real.
fn open_watched(cx: &mut TestAppContext) -> (tempfile::TempDir, PathBuf, AnyWindowHandle) {
    // The watcher reports from a thread of its own.
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.remove_global::<Unwatched>();
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_recent(&demo, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    (dir, demo, handle)
}

/// Draws the window until it shows what is expected, then closes it.
fn wait_for(cx: &mut TestAppContext, handle: AnyWindowHandle, is_shown: impl Fn(&Window) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let shown = cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            is_shown(window)
        });
        if shown.unwrap() {
            break;
        }
        assert!(Instant::now() < end, "the change does not show");
        std::thread::sleep(Duration::from_millis(50));
        // The files rest between two readings.
        cx.executor().advance_clock(Duration::from_secs(10));
    }
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_commit_made_in_a_terminal_shows_by_itself(cx: &mut TestAppContext) {
    let (_dir, demo, handle) = open_watched(cx);
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "Far away"]);
    wait_for(cx, handle, |window| {
        let newest = window.find(("commit-row", 0usize));
        newest.label() == Some("Far away")
    });
}

#[gpui_kit::test]
fn a_file_saved_in_an_editor_shows_by_itself(cx: &mut TestAppContext) {
    let (_dir, demo, handle) = open_watched(cx);
    let folder = demo.join("src");
    std::fs::create_dir_all(&folder).unwrap();
    let saves = std::cell::Cell::new(0);
    wait_for(cx, handle, |window| {
        // Saved again until it shows: the folders may not be watched yet the first time.
        saves.set(saves.get() + 1);
        std::fs::write(folder.join("new.txt"), saves.get().to_string()).unwrap();
        window.try_find("working-row").is_some()
    });
}
