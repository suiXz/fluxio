mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::{git, open_demo, open_test_window};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_app::ui::workspace::Workspace;
use fluxio_git::programs::{GitProgram, GitPrograms};
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(|_| GitPrograms {
                programs: vec![GitProgram {
                    path: "git".into(),
                    version: "test".into(),
                }],
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        })
    });
    Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    }
}

fn label(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Option<String> {
    let id = id.into();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let element = window.try_find(id)?;
        Some(element.label().unwrap_or_default().to_owned())
    })
    .unwrap()
}

/// Lets time pass on screen, a little at a time.
fn wait(cx: &mut TestAppContext, handle: AnyWindowHandle, time: Duration) {
    let step = Duration::from_millis(50);
    for _ in 0..time.as_millis() / step.as_millis() {
        cx.executor().advance_clock(step);
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn done(&self, cx: &mut TestAppContext, title: &str) {
        let title = title.to_owned();
        cx.update(|cx| {
            self.view.update(cx, |view, cx| {
                view.announce(title, String::new(), cx);
            })
        });
    }

    fn failed(&self, cx: &mut TestAppContext, title: &str) {
        let title = title.to_owned();
        cx.update(|cx| {
            self.view.update(cx, |view, cx| {
                view.show_failure(title, "Why".into(), cx);
            })
        });
    }

    /// Titles on screen, the oldest first.
    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..12usize)
            .filter_map(|id| label(cx, self.handle, ("notification-title", id)))
            .collect()
    }

    fn text(&self, cx: &mut TestAppContext, id: usize) -> Option<String> {
        label(cx, self.handle, ("notification-text", id))
    }
}

#[gpui_kit::test]
fn a_success_leaves_after_ten_seconds(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.done(cx, "Done");
    wait(cx, fixture.handle, Duration::from_secs(9));
    assert_eq!(fixture.titles(cx), ["Done"]);
    wait(cx, fixture.handle, Duration::from_secs(2));
    assert!(fixture.titles(cx).is_empty());
}

#[gpui_kit::test]
fn an_error_stays_until_it_is_closed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.failed(cx, "First");
    fixture.failed(cx, "Second");
    wait(cx, fixture.handle, Duration::from_secs(30));
    assert_eq!(fixture.titles(cx), ["First", "Second"]);
    fixture.click(cx, ("notification-close", 0usize));
    assert_eq!(fixture.titles(cx), ["Second"]);
    cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    assert!(fixture.titles(cx).is_empty());
}

#[gpui_kit::test]
fn the_countdown_stops_under_the_pointer(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.done(cx, "Read");
    fixture.done(cx, "Not read");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let over = window.find(("notification", 0usize)).bounds().center();
        window.pointer_move(over, None, cx);
    })
    .unwrap();
    wait(cx, fixture.handle, Duration::from_secs(15));
    assert_eq!(fixture.titles(cx), ["Read"]);
    cx.update_window(fixture.handle, |_, window, cx| {
        window.pointer_move(gpui_kit::Point::default(), None, cx)
    })
    .unwrap();
    wait(cx, fixture.handle, Duration::from_secs(11));
    assert!(fixture.titles(cx).is_empty());
}

#[gpui_kit::test]
fn a_fifth_one_takes_the_place_of_the_oldest_success(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.failed(cx, "Error");
    for title in ["1", "2", "3", "4"] {
        fixture.done(cx, title);
    }
    assert_eq!(fixture.titles(cx), ["Error", "2", "3", "4"]);
    for title in ["a", "b", "c", "d"] {
        fixture.failed(cx, title);
    }
    assert_eq!(fixture.titles(cx), ["a", "b", "c", "d"]);
}

#[gpui_kit::test]
fn long_errors_stay_inside_the_window(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let why = "One more line\n".repeat(40);
    for title in ["1", "2", "3", "4"] {
        cx.update(|cx| {
            fixture.view.update(cx, |view, cx| {
                view.show_failure(title.into(), why.clone(), cx)
            })
        });
    }
    cx.update_window(fixture.handle, |_, window, cx| {
        window.resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(400.)));
        window.render_frame(cx);
        let stack = window.find("notifications").bounds();
        assert!(stack.top() >= gpui_kit::px(0.), "{stack:?}");
        let card = window.find(("notification", 0usize)).bounds();
        assert!(card.size.height > gpui_kit::px(100.), "not squeezed");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_fetch_names_what_it_brought(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.click(cx, "fetch");
    assert_eq!(fixture.titles(cx), ["Fetch done"]);
    assert_eq!(fixture.text(cx, 0).as_deref(), Some("Nothing new."));

    let parent = fixture.demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    git(
        &other,
        &["commit", "-q", "--allow-empty", "-m", "Elsewhere"],
    );
    git(&other, &["push", "-q", "origin", "HEAD:main", "HEAD:new"]);
    fixture.click(cx, "fetch");
    let text = fixture.text(cx, 1);
    assert_eq!(text.as_deref(), Some("Updated: origin/main, origin/new"));
}

#[gpui_kit::test]
fn a_commit_is_announced_but_not_a_stage(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["config", "user.name", "Test"]);
    git(
        &fixture.demo,
        &["config", "user.email", "test@example.test"],
    );
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    wait(cx, fixture.handle, Duration::from_secs(1));
    fixture.click(cx, "working-row");
    fixture.click(cx, "stage-all");
    assert!(fixture.titles(cx).is_empty());
    let commit = fluxio_git::actions::GitAction::Commit {
        message: "One\n\nWhy".into(),
    };
    cx.update(|cx| {
        fixture
            .view
            .update(cx, |view, cx| view.run_action(commit, cx))
    });
    cx.run_until_parked();
    assert_eq!(fixture.titles(cx), ["Commit done"]);
    assert_eq!(fixture.text(cx, 0).as_deref(), Some("One"));
}

#[gpui_kit::test]
fn a_notification_waits_for_its_tab(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let repos = ["alpha", "beta"].map(|name| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", name]);
        path.canonicalize().unwrap()
    });
    cx.update(fluxio_app::ui::actions::bind_keys);
    let settings = dir.path().join("settings");
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings, window, cx))
    });
    let show = |cx: &mut TestAppContext, index: usize| {
        cx.update_window(handle, |_, window, cx| {
            workspace.update(cx, |w, cx| w.open_recent(&repos[index], window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    };
    show(cx, 0);
    let alpha = cx.update(|cx| workspace.read(cx).active_repo().unwrap().clone());
    show(cx, 1);
    cx.update(|cx| alpha.update(cx, |view, cx| view.announce("Done".into(), "".into(), cx)));
    wait(cx, handle, Duration::from_secs(20));
    assert_eq!(label(cx, handle, ("notification-title", 0usize)), None);
    show(cx, 0);
    let title = label(cx, handle, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Done"));
    wait(cx, handle, Duration::from_secs(11));
    assert_eq!(label(cx, handle, ("notification-title", 0usize)), None);
}
