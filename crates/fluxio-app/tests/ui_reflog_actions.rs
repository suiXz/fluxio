mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture.press(cx, "secondary-y");
    fixture
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(keys, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Index in the reflog of the first entry that moved to `sha`.
    fn entry_of(&self, cx: &mut TestAppContext, sha: &str) -> usize {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let entries = view.reflog().unwrap().entries().unwrap();
            entries.iter().position(|e| e.new.as_str() == sha).unwrap()
        })
    }

    fn right_click(&self, cx: &mut TestAppContext, target: impl Into<ElementId>) {
        let target = target.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(target, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn has_entry(&self, cx: &mut TestAppContext, label: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    }

    fn choose(&self, cx: &mut TestAppContext, label: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn at(&self, what: &str) -> String {
        git(&self.demo, &["rev-parse", what])
    }
}

/// A commit made, then left by a reset: only the reflog still knows it.
fn lose_a_commit(demo: &Path) {
    git(demo, &["commit", "-q", "--allow-empty", "-m", "Lost work"]);
    git(demo, &["reset", "-q", "--soft", "HEAD~1"]);
}

#[gpui_kit::test]
fn the_entry_menu_offers_what_can_be_done_there(cx: &mut TestAppContext) {
    let fixture = open(cx, lose_a_commit);
    let lost = git(&fixture.demo, &["rev-parse", "HEAD@{1}"]);
    let index = fixture.entry_of(cx, &lost);
    fixture.right_click(cx, ("reflog-entry", index));
    for label in [
        "Create a Branch Here…",
        "Create a Tag Here…",
        "Checkout",
        "Put main Back Here…",
        "Compare with Current Branch",
        "Copy SHA",
        &format!("Copy HEAD@{{{index}}}"),
    ] {
        assert!(fixture.has_entry(cx, label), "{label}");
    }
}

#[gpui_kit::test]
fn the_branch_is_put_back_on_a_lost_commit_and_the_move_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, lose_a_commit);
    let before = fixture.at("main");
    let lost = fixture.at("HEAD@{1}");
    let index = fixture.entry_of(cx, &lost);
    fixture.right_click(cx, ("reflog-entry", index));
    fixture.choose(cx, "Put main Back Here…");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some(format!("Put main back on HEAD@{{{index}}}?").as_str())
    );
    let text = fixture.label(cx, "prompt-text").unwrap_or_default();
    assert!(text.ends_with("Lost work. No commit leaves it."), "{text}");
    let list = fixture.label(cx, "prompt-list").unwrap_or_default();
    assert_eq!(list, format!("+ {} Lost work", &lost[..7]));
    assert!(fixture.label(cx, "prompt-warning").is_none());
    assert_eq!(
        fixture.label(cx, "prompt-confirm").as_deref(),
        Some("Put main Back")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("main"), lost);
    assert_eq!(
        fixture.label(cx, ("notification-title", 0usize)).as_deref(),
        Some("Branch moved")
    );
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), before);
    assert_eq!(
        fixture.label(cx, ("notification-title", 1usize)).as_deref(),
        Some("Move undone")
    );
}

#[gpui_kit::test]
fn going_back_warns_about_commits_never_pushed(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["commit", "-q", "--allow-empty", "-m", "Fresh work"]);
    });
    let earlier = fixture.at("HEAD~1");
    let index = fixture.entry_of(cx, &earlier);
    fixture.right_click(cx, ("reflog-entry", index));
    fixture.choose(cx, "Put main Back Here…");
    let text = fixture.label(cx, "prompt-text").unwrap_or_default();
    assert!(
        text.ends_with("1 commit leaves it and stays in the reflog."),
        "{text}"
    );
    let list = fixture.label(cx, "prompt-list").unwrap_or_default();
    assert!(
        list.starts_with("− ") && list.ends_with("Fresh work"),
        "{list}"
    );
    assert_eq!(
        fixture.label(cx, "prompt-warning").as_deref(),
        Some("1 commit leaving the branch was never pushed: only the reflog will keep it.")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("main"), earlier);
    assert_eq!(
        git(&fixture.demo, &["log", "-1", "--format=%s", "HEAD@{1}"]),
        "Fresh work"
    );
}

#[gpui_kit::test]
fn a_lost_commit_is_checked_out_from_its_pane(cx: &mut TestAppContext) {
    let fixture = open(cx, lose_a_commit);
    let lost = fixture.at("HEAD@{1}");
    let index = fixture.entry_of(cx, &lost);
    fixture.click(cx, ("reflog-entry", index));
    assert!(fixture.label(cx, "reflog-create-branch").is_some());
    fixture.click(cx, "reflog-checkout");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some(format!("Checkout {}?", &lost[..7]).as_str())
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.at("HEAD"), lost);
    assert_eq!(
        git(&fixture.demo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "HEAD"
    );
}

#[gpui_kit::test]
fn an_entry_is_compared_with_the_current_branch(cx: &mut TestAppContext) {
    let fixture = open(cx, lose_a_commit);
    let lost = fixture.at("HEAD@{1}");
    let index = fixture.entry_of(cx, &lost);
    fixture.right_click(cx, ("reflog-entry", index));
    fixture.choose(cx, "Compare with Current Branch");
    cx.update(|cx| {
        let view = fixture.view.read(cx);
        assert!(view.reflog().is_none());
        let comparison = view.comparison().expect("comparison");
        assert_eq!(comparison.target.as_ref().unwrap().as_str(), lost);
    });
}
