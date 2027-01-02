mod common;

use std::path::Path;

use common::{SYSTEMS, as_if_on, git, make_demo, open_test_window, resize};
use fluxio_app::settings::{Column, Settings, WheelZoom};
use fluxio_app::ui::actions::{ZoomOut, ZoomReset};
use fluxio_app::ui::workspace::Workspace;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, ElementId, Entity, Modifiers, OperatingSystem, Pixels,
    ScrollDelta, TestAppContext, point, px,
};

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
    cx.update_window(handle, |_, window, cx| window.press("secondary-=", cx))
        .unwrap();
    assert_eq!(zoom(cx, &workspace), 1.1);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary--", cx);
        window.press("secondary--", cx);
    })
    .unwrap();
    assert_eq!(zoom(cx, &workspace), 0.9);
    cx.update_window(handle, |_, window, cx| window.press("secondary-à", cx))
        .unwrap();
    assert_eq!(zoom(cx, &workspace), 1.0);
    assert_eq!(Settings::load(&settings).zoom, 1.0);
}

#[gpui_kit::test]
fn the_wheel_zooms_with_the_key_of_the_system(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for os in SYSTEMS {
        as_if_on(cx, os);
        let (handle, workspace) = open_workspace(cx, &dir.path().join(format!("{os:?}")), None);
        let turn = |cx: &mut TestAppContext, keys: Modifiers| {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.change_modifiers(keys, cx);
                let up = ScrollDelta::Pixels(point(px(0.), px(45.)));
                window.scroll("welcome", up, cx);
                window.change_modifiers(Modifiers::default(), cx);
            })
            .unwrap();
            cx.run_until_parked();
            zoom(cx, &workspace)
        };
        let command = cx.update(|cx| Modifiers::secondary_key(cx));
        let other = match os {
            OperatingSystem::Mac => Modifiers::control(),
            _ => Modifiers::super_key(),
        };
        assert_eq!(turn(cx, Modifiers::default()), 1.0, "{os:?}");
        assert_eq!(turn(cx, other), 1.0, "{os:?}");
        assert_eq!(turn(cx, command), 1.1, "{os:?}");
    }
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

fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, key: &str, times: usize) {
    for _ in 0..times {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

fn click(cx: &mut TestAppContext, handle: AnyWindowHandle, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn bounds(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Bounds<Pixels> {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        window.find(id).bounds()
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_whole_layout_follows_the_zoom(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let settings = dir.path().join("settings");
    let (handle, _workspace) = open_workspace(cx, &settings, Some(&demo));
    // Room for every column, even zoomed: a narrow list cuts the labels for the messages.
    resize(cx, handle, 1900., 1100.);
    let heights: [ElementId; 6] = [
        "tab-bar".into(),
        "commit-header".into(),
        ("commit-row", 3usize).into(),
        ("graph-node", 3usize).into(),
        ("detail-file", 0usize).into(),
        "section:Local".into(),
    ];
    // Not the graph column: it gives way to the message once the list is short of room.
    let widths: [ElementId; 4] = [
        ("graph-node", 3usize).into(),
        "header-refs".into(),
        "refs-panel".into(),
        "detail-panel".into(),
    ];
    let measure = |cx: &mut TestAppContext| -> Vec<(String, f32)> {
        let tall = heights.iter().map(|id| {
            let height = bounds(cx, handle, id.clone()).size.height;
            (format!("height of {id:?}"), height.into())
        });
        let mut all: Vec<(String, f32)> = tall.collect();
        for id in &widths {
            let width = bounds(cx, handle, id.clone()).size.width;
            all.push((format!("width of {id:?}"), width.into()));
        }
        all
    };
    let normal = measure(cx);
    for (key, times, zoom) in [("secondary-=", 5, 1.5), ("secondary--", 8, 0.7)] {
        press(cx, handle, key, times);
        for ((name, before), (_, after)) in normal.iter().zip(measure(cx)) {
            assert!(
                (after - before * zoom).abs() <= 1.0,
                "{name}: {before} at 100 %, {after} at {zoom}"
            );
        }
    }
}

#[gpui_kit::test]
fn zooming_stays_on_the_same_commits(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("long");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    for i in 0..120 {
        let message = format!("c{i}");
        git(&repo, &["commit", "-q", "--allow-empty", "-m", &message]);
    }
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_workspace(cx, &settings, Some(&repo));
    let view = cx.update(|cx| workspace.read(cx).active_repo().unwrap().clone());
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(70, cx)));
    let top = |cx: &mut TestAppContext| {
        let list = bounds(cx, handle, "commit-scroll");
        (0..120usize)
            .find(|row| {
                cx.update_window(handle, |_, window, _| {
                    window
                        .try_find(("commit-row", *row))
                        .is_some_and(|row| row.bounds().bottom() > list.top() + px(1.))
                })
                .unwrap()
            })
            .unwrap()
    };
    let before = top(cx);
    assert!(before > 30, "{before}");
    for (key, times) in [("secondary-=", 4), ("secondary-0", 1)] {
        press(cx, handle, key, times);
        let after = top(cx);
        assert!(before.abs_diff(after) <= 1, "{before} then {after}");
    }
}

#[gpui_kit::test]
fn the_diff_and_its_navigation_follow_the_zoom(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("diff");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    for word in ["before", "after"] {
        let lines: String = (0..400)
            .map(|i| match i % 20 {
                10 => format!("{word} {i}\n"),
                _ => format!("line {i}\n"),
            })
            .collect();
        std::fs::write(repo.join("a.txt"), lines).unwrap();
        git(&repo, &["add", "a.txt"]);
        git(&repo, &["commit", "-q", "-m", word]);
    }
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_workspace(cx, &settings, Some(&repo));
    let view = cx.update(|cx| workspace.read(cx).active_repo().unwrap().clone());
    press(cx, handle, "secondary-=", 5);
    click(cx, handle, ("detail-file", 0usize));
    assert_eq!(
        bounds(cx, handle, ("diff-hunk", 0usize)).size.height,
        px(30.)
    );
    for _ in 0..6 {
        cx.update(|cx| view.update(cx, |view, cx| view.step_hunk(1, cx)));
    }
    let list = bounds(cx, handle, "diff-scroll").top();
    let header = bounds(cx, handle, ("diff-hunk", 6usize)).top();
    assert!((header - list).abs() <= px(1.), "{header:?} != {list:?}");
    click(cx, handle, "diff-blame");
    assert_eq!(
        bounds(cx, handle, ("blame-line", 130usize)).size.height,
        px(30.)
    );
}

#[gpui_kit::test]
fn the_message_stays_readable_beside_every_column(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_workspace(cx, &settings, Some(&demo));
    let view = cx.update(|cx| workspace.read(cx).active_repo().unwrap().clone());
    for column in [Column::Author, Column::Date, Column::Sha] {
        cx.update(|cx| view.update(cx, |view, cx| view.toggle_column(column, cx)));
    }
    press(cx, handle, "secondary-=", 5);
    let message = bounds(cx, handle, ("commit-message", 3usize));
    let header = bounds(cx, handle, "header-message");
    assert!(message.size.width >= px(240.), "{message:?}");
    let author = bounds(cx, handle, "header-author").left();
    let cell = bounds(cx, handle, ("commit-author", 3usize)).left();
    assert!((author - cell).abs() <= px(1.), "{author:?} != {cell:?}");
    assert!((header.left() - message.left()).abs() <= px(1.));
}
