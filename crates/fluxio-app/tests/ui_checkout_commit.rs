mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

const PLAIN: &str = "Fix date format";
const ENTRY: &str = "Checkout This Commit…";

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["stash", "-q", "--include-untracked"]);
    git(&demo, &["stash", "drop", "-q"]);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

fn current(demo: &Path) -> String {
    git(demo, &["branch", "--show-current"])
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn on_window(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        self.on_window(cx, |window, cx| window.click(id, cx));
    }

    fn row_of(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let commits = &self.view.read(cx).snapshot().unwrap().commits;
            commits.iter().position(|c| c.summary == summary).unwrap()
        })
    }

    fn sha(&self, cx: &mut TestAppContext, summary: &str) -> String {
        let row = self.row_of(cx, summary);
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            snapshot.commits[row].id.to_string()
        })
    }

    fn double_click(&self, cx: &mut TestAppContext, summary: &str) {
        let row = self.row_of(cx, summary);
        self.on_window(cx, |window, cx| {
            window.double_click(("commit-message", row), cx)
        });
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        self.on_window(cx, |window, cx| window.press(keys, cx));
    }

    fn type_name(&self, cx: &mut TestAppContext, name: &str) {
        self.on_window(cx, |window, cx| window.input(name, cx));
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

    /// Goes on a commit without any branch, from the graph.
    fn look_at(&self, cx: &mut TestAppContext, summary: &str) {
        self.double_click(cx, summary);
        self.click(cx, "landing-look");
        self.reload(cx);
    }

    /// Commits while HEAD is on no branch.
    fn commit(&self, cx: &mut TestAppContext, message: &str) {
        git(
            &self.demo,
            &["commit", "-q", "--allow-empty", "-m", message],
        );
        self.reload(cx);
    }
}

#[gpui_kit::test]
fn a_double_click_asks_and_moves_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let sha = fixture.sha(cx, PLAIN);
    fixture.double_click(cx, PLAIN);
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(title, Some(format!("Checkout {}?", &sha[..7])));
    assert_eq!(fixture.label(cx, "landing-commit").as_deref(), Some(PLAIN));
    assert_eq!(fixture.label(cx, "landing-checkout"), None);
    // No branch is there and no name is typed: Enter has nothing to do.
    fixture.press(cx, "enter");
    assert!(fixture.label(cx, "prompt").is_some());
    assert_eq!(current(&fixture.demo), "main");
    fixture.press(cx, "escape");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(current(&fixture.demo), "main");
}

#[gpui_kit::test]
fn a_name_creates_a_branch_there(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let sha = fixture.sha(cx, PLAIN);
    fixture.double_click(cx, PLAIN);
    fixture.type_name(cx, "from-here");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "from-here");
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), sha);
}

#[gpui_kit::test]
fn just_look_leaves_every_branch_and_the_toolbar_leads_back(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let sha = fixture.sha(cx, PLAIN);
    assert_eq!(fixture.label(cx, "toolbar-no-branch"), None);
    assert_eq!(fixture.label(cx, "toolbar-back"), None);
    fixture.look_at(cx, PLAIN);
    assert_eq!(current(&fixture.demo), "");
    assert_eq!(git(&fixture.demo, &["rev-parse", "HEAD"]), sha);
    let said = fixture.label(cx, "toolbar-no-branch");
    assert_eq!(said.as_deref(), Some("on no branch"));
    let row = fixture.row_of(cx, PLAIN);
    let label = fixture.label(cx, ("ref-label", row));
    assert_eq!(label.as_deref(), Some("HEAD"));
    // From one commit to another, the way back stays the branch.
    fixture.look_at(cx, "Rename config");
    let back = fixture.label(cx, "toolbar-back");
    assert_eq!(back.as_deref(), Some("Back to main"));
    fixture.click(cx, "toolbar-back");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(current(&fixture.demo), "main");
    fixture.reload(cx);
    assert_eq!(fixture.label(cx, "toolbar-back"), None);
    assert_eq!(fixture.label(cx, ("ref-label", row)), None);
}

#[gpui_kit::test]
fn the_way_back_asks_when_commits_would_be_left(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.look_at(cx, PLAIN);
    fixture.commit(cx, "Made on no branch");
    fixture.click(cx, "toolbar-back");
    assert_eq!(current(&fixture.demo), "");
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("1 commit made here"), "{text}");
    let list = fixture.label(cx, "prompt-list").unwrap();
    assert!(list.ends_with("Made on no branch"), "{list}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(current(&fixture.demo), "main");
}

#[gpui_kit::test]
fn commits_that_a_new_branch_keeps_ask_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.look_at(cx, PLAIN);
    fixture.commit(cx, "Made on no branch");
    git(&fixture.demo, &["branch", "kept"]);
    fixture.reload(cx);
    fixture.click(cx, "toolbar-back");
    assert_eq!(fixture.label(cx, "prompt"), None);
    assert_eq!(current(&fixture.demo), "main");
}

#[gpui_kit::test]
fn no_way_back_to_a_deleted_branch(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.look_at(cx, PLAIN);
    git(&fixture.demo, &["branch", "-qD", "main"]);
    fixture.reload(cx);
    assert!(fixture.label(cx, "toolbar-no-branch").is_some());
    assert_eq!(fixture.label(cx, "toolbar-back"), None);
}

#[gpui_kit::test]
fn a_branch_on_the_commit_comes_first(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.double_click(cx, "Report polish");
    let branch = fixture.label(cx, "landing-checkout");
    assert_eq!(branch.as_deref(), Some("Checkout feature/report"));
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "feature/report");
}

#[gpui_kit::test]
fn a_name_wins_over_the_branch_on_the_commit(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.double_click(cx, "Report polish");
    fixture.type_name(cx, "mine");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "mine");
}

#[gpui_kit::test]
fn a_remote_branch_without_a_local_one_is_followed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["branch", "-qD", "feature/export"]);
    fixture.reload(cx);
    fixture.double_click(cx, "Tweak export on remote");
    let branch = fixture.label(cx, "landing-checkout");
    assert_eq!(branch.as_deref(), Some("Checkout origin/feature/export"));
    fixture.click(cx, "landing-checkout");
    assert_eq!(current(&fixture.demo), "feature/export");
}

#[gpui_kit::test]
fn the_menu_asks_the_same(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let row = fixture.row_of(cx, PLAIN);
    fixture.on_window(cx, |window, cx| window.right_click(("commit-row", row), cx));
    fixture.on_window(cx, |window, cx| {
        let entry = window.find_by_label(ENTRY).bounds();
        let back = window.find_by_label("Put main Back Here…").bounds();
        assert!(entry.bottom() <= back.top());
        let centre = entry.center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    });
    fixture.click(cx, "landing-look");
    assert_eq!(current(&fixture.demo), "");
}

#[gpui_kit::test]
fn the_commit_of_head_has_nothing_to_look_at(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let head = git(&fixture.demo, &["log", "-1", "--format=%s"]);
    fixture.double_click(cx, &head);
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("You are on this commit"), "{text}");
    assert_eq!(fixture.label(cx, "landing-look"), None);
    assert_eq!(fixture.label(cx, "landing-checkout"), None);
}

#[gpui_kit::test]
fn changes_in_the_way_are_never_lost(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let notes = fixture.demo.join("NOTES.md");
    std::fs::write(&notes, "mine\n").unwrap();
    fixture.reload(cx);
    fixture.double_click(cx, PLAIN);
    fixture.click(cx, "landing-look");
    assert_eq!(current(&fixture.demo), "main");
    let files = fixture.label(cx, ("notification-files", 0usize));
    assert_eq!(files.as_deref(), Some("NOTES.md"));
    assert_eq!(std::fs::read_to_string(notes).unwrap(), "mine\n");
}

#[gpui_kit::test]
fn nothing_is_checked_out_during_a_merge(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let merge = ["merge", "--no-commit", "--no-ff", "feature/export"];
    git(&fixture.demo, &merge);
    fixture.reload(cx);
    fixture.double_click(cx, "Report polish");
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("An operation is in progress"), "{text}");
    fixture.click(cx, "landing-checkout");
    fixture.click(cx, "landing-look");
    fixture.type_name(cx, "mine");
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "main");
    assert!(fixture.label(cx, "prompt").is_some());
}

#[gpui_kit::test]
fn a_double_click_on_a_stash_asks_nothing(cx: &mut TestAppContext) {
    let fixture = open(cx);
    std::fs::write(fixture.demo.join("aside.txt"), "aside\n").unwrap();
    git(&fixture.demo, &["stash", "push", "-qu", "-m", "aside"]);
    fixture.reload(cx);
    let row = cx.update(|cx| {
        let snapshot = fixture.view.read(cx).snapshot().unwrap();
        (0..snapshot.commits.len()).find(|&row| snapshot.is_stash(row))
    });
    let row = row.unwrap();
    fixture.on_window(cx, |window, cx| {
        window.double_click(("commit-message", row), cx)
    });
    assert_eq!(fixture.label(cx, "prompt"), None);
}

#[gpui_kit::test]
fn the_answers_are_on_one_line(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let long = "feature/a-very-long-name-that-no-button-has-the-room-to-show-whole";
    git(&fixture.demo, &["branch", "-qm", "feature/report", long]);
    fixture.reload(cx);
    fixture.double_click(cx, "Report polish");
    fixture.on_window(cx, |window, _| {
        let ids = ["prompt-cancel", "landing-look", "prompt-confirm"];
        let checkout = window.find("landing-checkout").bounds();
        for id in ids {
            let other = window.find(id).bounds();
            assert_eq!(other.top(), checkout.top(), "{id}");
            assert_eq!(other.size.height, checkout.size.height, "{id}");
            assert!(other.right() <= checkout.left(), "{id}");
        }
        assert!(checkout.right() <= window.find("prompt").bounds().right());
    });
    assert_eq!(fixture.label(cx, ("landing-branch", 0usize)), None);
}

#[gpui_kit::test]
fn one_of_several_branches_is_chosen(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["branch", "second", "feature/report"]);
    fixture.reload(cx);
    fixture.double_click(cx, "Report polish");
    let choice = |cx: &mut TestAppContext, index: usize| {
        fixture.label(cx, ("landing-branch", index)).unwrap()
    };
    assert_eq!(choice(cx, 0), "◉ feature/report");
    assert_eq!(choice(cx, 1), "○ second");
    fixture.click(cx, ("landing-branch", 1usize));
    assert_eq!(choice(cx, 1), "◉ second");
    let button = fixture.label(cx, "landing-checkout");
    assert_eq!(button.as_deref(), Some("Checkout second"));
    assert_eq!(current(&fixture.demo), "main");
    // The keyboard is still in the question.
    fixture.press(cx, "enter");
    assert_eq!(current(&fixture.demo), "second");
}

#[gpui_kit::test]
fn a_name_stays_on_the_commit_of_head(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["tag", "v9.0", &fixture.sha(cx, PLAIN)]);
    fixture.reload(cx);
    fixture.look_at(cx, PLAIN);
    let row = fixture.row_of(cx, PLAIN);
    let label = fixture.label(cx, ("ref-label", row));
    assert_eq!(label.as_deref(), Some("v9.0"));
    assert!(fixture.label(cx, ("label-current", row)).is_some());
    assert!(fixture.label(cx, ("label-tag", row)).is_some());
    // A branch comes before the tag, and only the names are counted.
    git(&fixture.demo, &["branch", "kept"]);
    fixture.reload(cx);
    let label = fixture.label(cx, ("ref-label", row));
    assert_eq!(label.as_deref(), Some("kept +1"));
    fixture.on_window(cx, |window, cx| window.double_click(("ref-label", row), cx));
    assert_eq!(current(&fixture.demo), "kept");
}
