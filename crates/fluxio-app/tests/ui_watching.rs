mod common;

use std::time::{Duration, Instant};

use common::{git, make_demo, open_test_window};
use fluxio_app::ui::workspace::{Unwatched, Workspace};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

#[gpui_kit::test]
fn a_commit_made_in_a_terminal_shows_by_itself(cx: &mut TestAppContext) {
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
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "Far away"]);
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let shown = cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let newest = window.find(("commit-row", 0usize));
            newest.label().unwrap_or_default().to_owned()
        });
        if shown.unwrap() == "Far away" {
            break;
        }
        assert!(Instant::now() < end, "the commit does not show");
        std::thread::sleep(Duration::from_millis(50));
    }
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}
