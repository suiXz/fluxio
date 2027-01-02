//! What a pull by rebase asks about the merges that were never sent.

mod common;

use std::path::{Path, PathBuf};

use common::{choose_in_menu, git, open_demo, resize, with_git};
use fluxio_app::settings::Settings;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

const REBASE: &str = "Pull (rebase)";
const KEEP: &str = "Pull (rebase, keep merges)";
const KEPT: &str = "1 new commit. Your merge is kept.";
const FLAT: &str = "1 new commit. Your commits are in a line, the merge is gone.";

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    _view: Entity<RepoView>,
}

fn write(root: &Path, file: &str, text: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-q", "-m", &format!("Write {file}")]);
}

/// `main` has a local commit and the merge of `export`, and `origin/main` a new commit.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    let upstream = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(&demo, &upstream);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    for root in [&demo, &other] {
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "user.email", "test@example.test"]);
    }
    push_elsewhere(&demo, "theirs.txt");
    write(&demo, "mine.txt", "mine\n");
    merge(&demo, "export", &["a.txt", "b.txt"]);
    prepare(&demo);
    let fixture = Fixture {
        dir,
        demo,
        handle,
        _view: view.clone(),
    };
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    fixture.label(cx, "toolbar");
    cx.run_until_parked();
    fixture
}

fn push_elsewhere(demo: &Path, file: &str) {
    let other = demo.parent().unwrap().join("other");
    write(&other, file, "theirs\n");
    git(&other, &["push", "-q", "origin", "main"]);
}

fn merge(demo: &Path, name: &str, files: &[&str]) {
    git(demo, &["switch", "-q", "-c", name, "main~1"]);
    for file in files {
        write(demo, file, name);
    }
    git(demo, &["switch", "-q", "main"]);
    git(demo, &["merge", "-q", "--no-ff", "--no-edit", name]);
}

fn touch_up(demo: &Path) {
    std::fs::write(demo.join("mine.txt"), "by hand\n").unwrap();
    git(demo, &["commit", "-q", "-a", "--amend", "--no-edit"]);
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

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(keys, cx);
        })
        .unwrap();
        cx.run_until_parked();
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

    fn title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, "prompt-title")
    }

    fn said(&self, cx: &mut TestAppContext, id: usize) -> Option<String> {
        self.label(cx, ("notification-text", id))
    }

    /// Merges of `main` that `origin/main` does not have; once rebased on it.
    fn local_merges(&self) -> usize {
        let base = git(&self.demo, &["merge-base", "main", "origin/main"]);
        assert_eq!(base, git(&self.demo, &["rev-parse", "origin/main"]));
        let range = "origin/main..main";
        git(&self.demo, &["rev-list", "--merges", range])
            .lines()
            .count()
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir.path().join("settings"))
    }
}

#[gpui_kit::test]
fn a_rebase_asks_whether_the_merge_stays(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    assert_eq!(fixture.title(cx).as_deref(), Some("Keep your merge?"));
    let text = "“Merge branch 'export'” is not on origin/main yet. \
                A plain rebase makes it disappear.";
    assert_eq!(fixture.label(cx, "prompt-text").as_deref(), Some(text));
    let keep = fixture.label(cx, "merges-keep");
    assert_eq!(keep.as_deref(), Some("◉ Keep the merge"));
    // It is a question, not a failure.
    assert_eq!(fixture.said(cx, 0), None);
    fixture.press(cx, "enter");
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.said(cx, 0).as_deref(), Some(KEPT));
    assert_eq!(fixture.local_merges(), 1);
    // Once: the button keeps its choice.
    let mode = fixture.label(cx, "pull-mode");
    assert_eq!(mode.as_deref(), Some("rebase"));
}

#[gpui_kit::test]
fn the_merge_can_go(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.click(cx, "merges-flat");
    let flat = fixture.label(cx, "merges-flat");
    assert_eq!(flat.as_deref(), Some("◉ Put in a line"));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.said(cx, 0).as_deref(), Some(FLAT));
    assert_eq!(fixture.local_merges(), 0);
}

#[gpui_kit::test]
fn the_answer_can_be_kept(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.click(cx, "merges-always");
    fixture.click(cx, "prompt-confirm");
    let mode = fixture.label(cx, "pull-mode");
    assert_eq!(mode.as_deref(), Some("rebase-merges"));
    push_elsewhere(&fixture.demo, "more.txt");
    fixture.click(cx, "pull");
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.said(cx, 1).as_deref(), Some(KEPT));
    assert_eq!(fixture.local_merges(), 1);
}

#[gpui_kit::test]
fn putting_in_a_line_can_be_kept_until_the_mode_is_chosen_again(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.click(cx, "merges-flat");
    fixture.click(cx, "merges-always");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.settings().flat_pulls.len(), 1);
    let add_merge = |name: &str| {
        push_elsewhere(&fixture.demo, &format!("{name}-theirs.txt"));
        merge(&fixture.demo, name, &[&format!("{name}.txt")]);
    };
    add_merge("login");
    fixture.click(cx, "pull");
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.local_merges(), 0);
    add_merge("search");
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    assert_eq!(fixture.title(cx).as_deref(), Some("Keep your merge?"));
    assert!(fixture.settings().flat_pulls.is_empty());
}

#[gpui_kit::test]
fn cancel_leaves_everything_as_it_was(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    let before = git(&fixture.demo, &["rev-parse", "main"]);
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.press(cx, "escape");
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.said(cx, 0), None);
    assert_eq!(git(&fixture.demo, &["rev-parse", "main"]), before);
}

#[gpui_kit::test]
fn changes_made_by_hand_are_shown_first(cx: &mut TestAppContext) {
    let fixture = open(cx, touch_up);
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    let title = "This merge has changes made by hand";
    assert_eq!(fixture.title(cx).as_deref(), Some(title));
    let files = fixture.label(cx, "merges-files");
    assert_eq!(files.as_deref(), Some("mine.txt"));
    assert_eq!(fixture.label(cx, "merges-diff"), None);
    fixture.click(cx, "merges-show");
    let diff = fixture.label(cx, "merges-diff");
    let lines = "mine.txt\n@@ -1 +1 @@\n-mine\n+by hand";
    assert_eq!(diff.as_deref(), Some(lines));
    fixture.click(cx, "merges-go-on");
    assert_eq!(fixture.title(cx).as_deref(), Some("Keep your merge?"));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.said(cx, 0).as_deref(), Some(KEPT));
    assert_eq!(fixture.local_merges(), 1);
}

#[gpui_kit::test]
fn keeping_the_merges_still_warns_about_the_changes(cx: &mut TestAppContext) {
    let fixture = open(cx, touch_up);
    choose_in_menu(cx, fixture.handle, "pull-menu", KEEP);
    fixture.click(cx, "merges-go-on");
    // Nothing else to ask.
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.said(cx, 0).as_deref(), Some(KEPT));
}

#[gpui_kit::test]
fn a_pull_with_a_merge_keeps_the_changes(cx: &mut TestAppContext) {
    let fixture = open(cx, touch_up);
    choose_in_menu(cx, fixture.handle, "pull-menu", KEEP);
    fixture.press(cx, "enter");
    assert_eq!(fixture.said(cx, 0).as_deref(), Some("1 new commit."));
    let mine = std::fs::read_to_string(fixture.demo.join("mine.txt")).unwrap();
    assert_eq!(mine, "by hand\n");
    let mode = fixture.label(cx, "pull-mode");
    assert_eq!(mode.as_deref(), Some("rebase-merges"));
}

#[gpui_kit::test]
fn the_answers_hold_when_the_files_are_put_aside(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    });
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.click(cx, "prompt-confirm");
    fixture.click(cx, ("notification-stash-pull", 0usize));
    assert_eq!(fixture.title(cx), None);
    assert_eq!(fixture.said(cx, 1).as_deref(), Some(KEPT));
    assert_eq!(fixture.local_merges(), 1);
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
}

#[gpui_kit::test]
fn a_refused_fast_forward_offers_to_keep_the_merges(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    let fast_forward = "Pull (fast-forward only)";
    choose_in_menu(cx, fixture.handle, "pull-menu", fast_forward);
    fixture.click(cx, ("notification-keep-merges", 0usize));
    assert_eq!(fixture.said(cx, 1).as_deref(), Some(KEPT));
    assert_eq!(fixture.local_merges(), 1);
}

#[gpui_kit::test]
fn a_merge_in_conflict_again_cannot_be_skipped(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["reset", "-q", "--hard", "main~1"]);
        git(demo, &["branch", "-q", "-D", "export"]);
        git(demo, &["switch", "-q", "-c", "export", "main~1"]);
        write(demo, "mine.txt", "export\n");
        git(demo, &["switch", "-q", "main"]);
        let merge = ["merge", "-q", "--no-commit", "-s", "ours", "export"];
        git(demo, &merge);
        std::fs::write(demo.join("mine.txt"), "both\n").unwrap();
        git(demo, &["add", "mine.txt"]);
        git(demo, &["commit", "-q", "--no-edit"]);
    });
    choose_in_menu(cx, fixture.handle, "pull-menu", KEEP);
    let text = "Rebase in progress, making “Merge branch 'export'” again: 1 file in conflict";
    let said = fixture.label(cx, "operation-text");
    assert_eq!(said.as_deref(), Some(text));
    assert_eq!(fixture.label(cx, "operation-skip"), None);
    assert!(fixture.label(cx, "operation-abort").is_some());
}

#[gpui_kit::test]
fn the_questions_fit_in_a_small_window(cx: &mut TestAppContext) {
    let fixture = open(cx, touch_up);
    resize(cx, fixture.handle, 640., 400.);
    choose_in_menu(cx, fixture.handle, "pull-menu", REBASE);
    fixture.click(cx, "merges-show");
    let in_sight = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            let confirm = window.find("prompt-confirm").bounds();
            assert!(f32::from(confirm.bottom()) <= 400., "{confirm:?}");
        })
        .unwrap();
    };
    in_sight(cx);
    fixture.click(cx, "merges-go-on");
    in_sight(cx);
}
