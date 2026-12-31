mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::model::merge_result::{BlockState, Side};
use fluxio_app::ui::conflict_margins::{Choice, Gesture};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

pub struct Fixture {
    pub _dir: tempfile::TempDir,
    pub demo: PathBuf,
    pub handle: AnyWindowHandle,
    pub view: Entity<RepoView>,
}

/// `main` and `origin/main` both change `files` since they parted.
pub fn conflicting_on(demo: &Path, files: &[&str]) {
    git(
        demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(demo, &["config", "user.name", "Test"]);
    git(demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    for file in files {
        std::fs::write(other.join(file), "a\ntheirs\nc\n").unwrap();
        std::fs::write(demo.join(file), "a\nmine\nc\n").unwrap();
    }
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "Theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    git(demo, &["add", "."]);
    git(demo, &["commit", "-q", "-m", "Mine"]);
}

pub fn open(cx: &mut TestAppContext, files: &[&str]) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    conflicting_on(&demo, files);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    // The pull stops on the conflicts and opens the list of files.
    fixture.click(cx, "pull");
    fixture
}

impl Fixture {
    pub fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    pub fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    pub fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    pub fn blocks(&self, cx: &mut TestAppContext) -> Vec<BlockState> {
        cx.read(|cx| self.view.read(cx).conflict_blocks())
    }

    pub fn text(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).conflict_text(cx))
    }

    pub fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_file_in_conflict_opens_in_three_columns(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    assert_eq!(f.label(cx, "conflict-editor"), None);
    f.click(cx, ("unstaged-file", 0usize));
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine")
    );
    assert_eq!(
        f.label(cx, "conflict-right-title").as_deref(),
        Some("origin/main · Theirs")
    );
    let header = f.label(cx, "conflict-file").unwrap();
    assert_eq!(
        header,
        "README.md — Merge of origin/main into main — file 1 of 1 — 1 conflict left"
    );
}

#[gpui_kit::test]
fn a_file_says_its_place_among_the_others(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md", "NOTES.md"]);
    f.click(cx, ("unstaged-file", 0usize));
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("NOTES.md — "), "{header}");
    assert!(header.contains("file 1 of 2"), "{header}");
}

#[gpui_kit::test]
fn an_open_block_shows_the_original_text(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    assert_eq!(f.blocks(cx), [BlockState::Open]);
    // Both kept "a" and "c" around their change: between them, the README as it was.
    let before = "a\n# Demo\n\nA demo repository.\nc\n";
    assert_eq!(f.text(cx).as_deref(), Some(before));
}

#[gpui_kit::test]
fn escape_closes_the_editor(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    assert!(f.label(cx, "conflict-editor").is_some());
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn the_editor_closes_when_the_merge_is_aborted(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, "operation-abort");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn the_editor_closes_when_the_file_is_resolved_elsewhere(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("stage-file", 0usize));
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

impl Fixture {
    fn on_disk(&self, file: &str) -> String {
        std::fs::read_to_string(self.demo.join(file)).unwrap()
    }

    fn status(&self) -> String {
        git(&self.demo, &["status", "--porcelain"])
    }
}

#[gpui_kit::test]
fn an_arrow_takes_a_side(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-right", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\ntheirs\nc\n"));
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Right)]);
    f.click(cx, ("conflict-take-left", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\nmine\nc\n"));
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
}

#[gpui_kit::test]
fn both_sides_one_after_the_other(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-both", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\nmine\ntheirs\nc\n"));
    f.click(cx, ("conflict-both", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\ntheirs\nmine\nc\n"));
    assert_eq!(f.blocks(cx), [BlockState::Both(Side::Right)]);
}

#[gpui_kit::test]
fn typing_in_a_block_counts_as_a_choice(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, "conflict-result");
    // Inside the block, not after it.
    // The same keys on every system: to the first line, then into the block.
    for _ in 0..20 {
        f.press(cx, "up");
    }
    f.press(cx, "down");
    f.press(cx, "right");
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("x", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.blocks(cx), [BlockState::Edited]);
    assert!(f.text(cx).unwrap().contains('x'));
}

#[gpui_kit::test]
fn save_is_off_while_a_block_is_open(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    let before = f.on_disk("README.md");
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), before);
    assert!(f.label(cx, "conflict-editor").is_some());
}

#[gpui_kit::test]
fn save_writes_stages_and_goes_to_the_next_file(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md", "NOTES.md"]);
    f.click(cx, ("unstaged-file", 0usize));
    f.click(cx, ("conflict-take-right", 0usize));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("NOTES.md"), "a\ntheirs\nc\n");
    let status = f.status();
    let staged = |l: &str| l == "M  NOTES.md";
    assert!(status.lines().any(staged), "{status}");
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("README.md — "), "{header}");
    assert!(header.contains("file 1 of 1"), "{header}");
}

#[gpui_kit::test]
fn saving_the_last_file_closes_and_lets_continue(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-right", 0usize));
    f.click(cx, "conflict-save");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    let banner = f.label(cx, "operation-text");
    let text = "Merge in progress: conflicts resolved, ready to continue";
    assert_eq!(banner.as_deref(), Some(text));
}

#[gpui_kit::test]
fn save_asks_before_overwriting_a_file_changed_on_disk(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    std::fs::write(f.demo.join("README.md"), "changed\n").unwrap();
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "changed\n");
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("README.md changed on disk"));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "a\nmine\nc\n");
}

#[gpui_kit::test]
fn a_rebase_moving_to_the_next_commit_leaves_nothing_stale(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    conflicting_on(&demo, &["README.md"]);
    std::fs::write(demo.join("README.md"), "a\nmine 2\nc\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Mine 2"]);
    git(&demo, &["fetch", "-q"]);
    // Started in a terminal: git stops on the first commit in conflict.
    let rebase = std::process::Command::new("git")
        .current_dir(&demo)
        .args(["rebase", "origin/main"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_EDITOR", ":")
        .output()
        .unwrap();
    assert!(!rebase.status.success());
    let f = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    f.reload(cx);
    f.click(cx, "operation-resolve");
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine")
    );
    // The server's version: the next commit, which changes "mine", stops on it again.
    f.click(cx, ("conflict-take-right", 0usize));
    f.click(cx, "conflict-save");
    f.click(cx, "operation-continue");
    // The next commit stops on README too: the editor is closed, and opens on fresh versions.
    assert_eq!(f.label(cx, "conflict-editor"), None);
    f.click(cx, "operation-resolve");
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine 2")
    );
    assert_eq!(f.blocks(cx), [BlockState::Open]);
}

#[gpui_kit::test]
fn a_file_deleted_on_one_side_is_kept_or_deleted_whole(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(
        &demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    git(&other, &["rm", "-q", "README.md"]);
    git(&other, &["commit", "-q", "-m", "Drop the README"]);
    git(&other, &["push", "-q", "origin", "main"]);
    std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Mine"]);
    let f = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    f.reload(cx);
    f.click(cx, "pull");
    f.click(cx, "operation-resolve");
    assert!(f.label(cx, "conflict-whole").is_some());
    assert_eq!(f.label(cx, "conflict-left"), None);
    assert!(f.label(cx, "conflict-keep-left").is_some());
    assert_eq!(f.label(cx, "conflict-keep-right"), None);
    f.click(cx, "conflict-delete");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    assert!(!f.demo.join("README.md").exists());
    let unmerged = git(&f.demo, &["diff", "--name-only", "--diff-filter=U"]);
    assert_eq!(unmerged, "");
}

#[gpui_kit::test]
fn save_keeps_windows_line_endings(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(
        &demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    std::fs::write(other.join("dos.txt"), "a\r\ntheirs\r\nc\r\n").unwrap();
    git(&other, &["add", "dos.txt"]);
    git(&other, &["commit", "-q", "-m", "Theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    std::fs::write(demo.join("dos.txt"), "a\r\nmine\r\nc\r\n").unwrap();
    git(&demo, &["add", "dos.txt"]);
    git(&demo, &["commit", "-q", "-m", "Mine"]);
    let f = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    f.reload(cx);
    f.click(cx, "pull");
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-both", 0usize));
    f.click(cx, "conflict-save");
    let saved = std::fs::read(f.demo.join("dos.txt")).unwrap();
    assert_eq!(saved, b"a\r\nmine\r\ntheirs\r\nc\r\n");
}

#[gpui_kit::test]
fn a_stash_in_conflict_opens_in_the_editor_too(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    // The newest stash changes the README; the branch changes it differently.
    std::fs::write(demo.join("README.md"), "# Demo\n\nChanged on the branch.\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Change the README"]);
    let f = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    f.reload(cx);
    f.click(cx, "stash-pop");
    f.click(cx, "working-row");
    f.click(cx, ("unstaged-file", 0usize));
    assert!(f.label(cx, "conflict-left").is_some());
    assert_eq!(
        f.label(cx, "conflict-right-title").as_deref(),
        Some("Other version")
    );
}

/// `file` goes from `base` to `theirs` on the server and to `mine` here, then a pull stops on it.
fn open_diverged(
    cx: &mut TestAppContext,
    file: &str,
    base: &str,
    theirs: &str,
    mine: &str,
) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(
        &demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["push", "-q", "origin", "main"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    std::fs::write(other.join(file), base).unwrap();
    git(&other, &["add", file]);
    git(&other, &["commit", "-q", "-m", "Base"]);
    git(&other, &["push", "-q", "origin", "main"]);
    git(&demo, &["pull", "-q", "--ff-only"]);
    std::fs::write(other.join(file), theirs).unwrap();
    git(&other, &["commit", "-q", "-am", "Theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    std::fs::write(demo.join(file), mine).unwrap();
    git(&demo, &["commit", "-q", "-am", "Mine"]);
    let f = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    f.reload(cx);
    f.click(cx, "pull");
    f
}

#[gpui_kit::test]
fn a_conflict_ending_in_an_accent_opens_and_paints(cx: &mut TestAppContext) {
    let f = open_diverged(cx, "fin.txt", "a\nfin é", "a\nfin è", "a\nfin ê");
    f.click(cx, "operation-resolve");
    assert_eq!(f.blocks(cx), [BlockState::Open]);
    f.click(cx, ("conflict-take-left", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\nfin ê"));
}

#[gpui_kit::test]
fn save_waits_while_git_is_busy(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    let before = f.on_disk("README.md");
    cx.update_window(f.handle, |_, window, cx| {
        f.view.update(cx, |view, cx| {
            view.fetch(cx);
            view.save_conflict(window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.on_disk("README.md"), before);
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("README.md — "), "{header}");
    let titles: Vec<_> = (0..3usize)
        .filter_map(|i| f.label(cx, ("notification-title", i)))
        .collect();
    assert!(titles.iter().any(|t| t == "Git is busy"), "{titles:?}");
}

#[gpui_kit::test]
fn save_asks_before_replacing_work_done_outside(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    // Resolved by hand in another editor, without the markers.
    std::fs::write(f.demo.join("README.md"), "done by hand\n").unwrap();
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "done by hand\n");
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("README.md was already edited"));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "a\nmine\nc\n");
}

#[gpui_kit::test]
fn new_versions_from_a_terminal_replace_the_open_ones(cx: &mut TestAppContext) {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    conflicting_on(&demo, &["README.md"]);
    std::fs::write(demo.join("README.md"), "a\nmine 2\nc\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Mine 2"]);
    git(&demo, &["fetch", "-q"]);
    let run = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(&demo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_EDITOR", ":")
            .output()
            .unwrap()
    };
    assert!(!run(&["rebase", "origin/main"]).status.success());
    let f = Fixture {
        _dir: dir,
        demo: demo.clone(),
        handle,
        view,
    };
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    f.reload(cx);
    f.click(cx, "operation-resolve");
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine")
    );
    // The user goes on in a terminal; the next commit stops on the same file.
    std::fs::write(demo.join("README.md"), "a\ntheirs\nc\n").unwrap();
    git(&demo, &["add", "README.md"]);
    assert!(!run(&["rebase", "--continue"]).status.success());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    f.reload(cx);
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine 2")
    );
}

impl Fixture {
    fn notification_titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..5usize)
            .filter_map(|i| self.label(cx, ("notification-title", i)))
            .collect()
    }
}

#[gpui_kit::test]
fn escape_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.press(cx, "escape");
    assert!(f.label(cx, "conflict-editor").is_some());
    let titles = f.notification_titles(cx);
    assert!(titles.iter().any(|t| t == "Unsaved choices"), "{titles:?}");
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn another_file_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md", "NOTES.md"]);
    f.click(cx, ("unstaged-file", 0usize));
    f.click(cx, ("conflict-take-left", 0usize));
    f.click(cx, "conflict-next-file");
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("NOTES.md — "), "{header}");
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
    f.click(cx, "conflict-next-file");
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("README.md — "), "{header}");
}

#[gpui_kit::test]
fn a_diff_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    let files = git(&f.demo, &["ls-files"]);
    let other = files
        .lines()
        .find(|p| *p != "README.md")
        .unwrap()
        .to_owned();
    std::fs::write(f.demo.join(&other), "changed\n").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    f.reload(cx);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    let row = (0..5usize)
        .find(|i| {
            f.label(cx, ("stage-file", *i))
                .is_some_and(|l| l.ends_with(&format!(" {other}")))
        })
        .expect("the other file is listed");
    f.click(cx, ("unstaged-file", row));
    assert!(f.label(cx, "conflict-editor").is_some());
    f.click(cx, ("unstaged-file", row));
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

impl Fixture {
    /// The blame of a file, as its menu in the side panel opens it.
    fn blame(&self, cx: &mut TestAppContext, file: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            let view = self.view.clone();
            view.update(cx, |view, cx| view.open_blame(file, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_blame_takes_the_place_of_the_editor(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.blame(cx, "README.md");
    assert!(f.label(cx, "blame-view").is_some());
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "blame-view"), None);
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn a_blame_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.blame(cx, "README.md");
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
    let titles = f.notification_titles(cx);
    assert!(titles.iter().any(|t| t == "Unsaved choices"), "{titles:?}");
    f.blame(cx, "README.md");
    assert!(f.label(cx, "blame-view").is_some());
}

#[gpui_kit::test]
fn a_search_takes_the_place_of_the_editor(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.press(cx, "secondary-f");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    assert!(f.label(cx, "search-bar").is_some());
}

#[gpui_kit::test]
fn a_search_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    // From another field: with the cursor in the text, these keys search the text.
    f.click(cx, "commit-title");
    f.press(cx, "secondary-f");
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
    let titles = f.notification_titles(cx);
    assert!(titles.iter().any(|t| t == "Unsaved choices"), "{titles:?}");
    f.press(cx, "secondary-f");
    assert!(f.label(cx, "search-bar").is_some());
}

#[gpui_kit::test]
fn the_branch_filter_asks_before_dropping_choices(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.press(cx, "secondary-alt-f");
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
    f.press(cx, "secondary-alt-f");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    assert!(f.label(cx, "refs-filter").is_some());
}

#[gpui_kit::test]
fn the_editor_takes_the_keyboard_back_with_its_tab(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        f.view.update(cx, |view, cx| view.activate(window, cx));
    })
    .unwrap();
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn the_editor_takes_the_keyboard_back_after_a_question(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    cx.update_window(f.handle, |_, window, cx| {
        f.view
            .update(cx, |view, cx| view.ask_new_remote(window, cx));
        window.render_frame(cx);
        window.press("escape", cx);
    })
    .unwrap();
    f.press(cx, TAKE_KEYS[0]);
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
}

#[gpui_kit::test]
fn a_new_choice_asks_again(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.press(cx, "escape");
    f.click(cx, ("conflict-take-right", 0usize));
    f.press(cx, "escape");
    assert!(f.label(cx, "conflict-editor").is_some());
}

#[gpui_kit::test]
fn an_undone_choice_leaves_without_asking(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    f.click(cx, "conflict-result");
    f.press(cx, "secondary-z");
    assert_eq!(f.blocks(cx), [BlockState::Open]);
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

impl Fixture {
    fn double_click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.double_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_double_click_on_save_does_not_overwrite(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    std::fs::write(f.demo.join("README.md"), "changed\n").unwrap();
    f.double_click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "changed\n");
    let titles = f.notification_titles(cx);
    assert!(
        titles.iter().any(|t| t == "README.md changed on disk"),
        "{titles:?}"
    );
}

#[gpui_kit::test]
fn a_second_change_on_disk_asks_again(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    std::fs::write(f.demo.join("README.md"), "changed\n").unwrap();
    f.click(cx, "conflict-save");
    std::fs::write(f.demo.join("README.md"), "changed again\n").unwrap();
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "changed again\n");
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "a\nmine\nc\n");
}

#[gpui_kit::test]
fn a_new_choice_asks_again_before_overwriting(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    std::fs::write(f.demo.join("README.md"), "changed\n").unwrap();
    f.click(cx, "conflict-save");
    f.click(cx, ("conflict-take-right", 0usize));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("README.md"), "changed\n");
}

#[gpui_kit::test]
fn a_double_click_on_next_file_steps_once(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md", "NOTES.md", "TODO.md"]);
    f.click(cx, ("unstaged-file", 0usize));
    let first = f.label(cx, "conflict-file").unwrap();
    assert!(first.contains("file 1 of 3"), "{first}");
    f.double_click(cx, "conflict-next-file");
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.contains("file 2 of 3"), "{header}");
}

/// Two conflicts, on "b" and on "f", with three common lines between them.
fn two_conflicts(cx: &mut TestAppContext) -> Fixture {
    let f = open_diverged(
        cx,
        "two.txt",
        "a\nb\nc\nd\ne\nf\ng\n",
        "a\nB2\nc\nd\ne\nF2\ng\n",
        "a\nB1\nc\nd\ne\nF1\ng\n",
    );
    f.click(cx, "operation-resolve");
    assert_eq!(f.blocks(cx), [BlockState::Open, BlockState::Open]);
    f
}

impl Fixture {
    fn current(&self, cx: &mut TestAppContext) -> Option<usize> {
        cx.read(|cx| self.view.read(cx).current_conflict(cx))
    }
}

#[gpui_kit::test]
fn alt_down_goes_to_the_next_conflict(cx: &mut TestAppContext) {
    let f = two_conflicts(cx);
    f.press(cx, "alt-down");
    assert_eq!(f.current(cx), Some(0));
    f.press(cx, "alt-down");
    assert_eq!(f.current(cx), Some(1));
    f.press(cx, "alt-down");
    assert_eq!(f.current(cx), Some(0));
    f.press(cx, "alt-up");
    assert_eq!(f.current(cx), Some(1));
}

/// The keys that take the left, the right and both here: the text field keeps some keys for itself,
/// and those are the ones of the system it is built for.
const TAKE_KEYS: [&str; 3] = match cfg!(target_os = "macos") {
    true => ["alt-cmd-left", "alt-cmd-right", "alt-cmd-b"],
    false => ["alt-left", "alt-right", "alt-b"],
};

#[gpui_kit::test]
fn keys_take_a_side_of_the_current_conflict(cx: &mut TestAppContext) {
    let [left, right, _] = TAKE_KEYS;
    let f = two_conflicts(cx);
    f.press(cx, "alt-down");
    f.press(cx, "alt-down");
    f.press(cx, right);
    assert_eq!(
        f.blocks(cx),
        [BlockState::Open, BlockState::Taken(Side::Right)]
    );
    f.press(cx, "alt-up");
    f.press(cx, left);
    assert_eq!(
        f.blocks(cx),
        [
            BlockState::Taken(Side::Left),
            BlockState::Taken(Side::Right)
        ]
    );
    // Nothing typed by the keys themselves.
    assert_eq!(f.text(cx).as_deref(), Some("a\nB1\nc\nd\ne\nF2\ng\n"));
}

#[gpui_kit::test]
fn keys_take_both_then_the_other_order(cx: &mut TestAppContext) {
    let [_, _, both] = TAKE_KEYS;
    let f = two_conflicts(cx);
    f.press(cx, "alt-down");
    f.press(cx, both);
    assert_eq!(f.blocks(cx)[0], BlockState::Both(Side::Left));
    f.press(cx, both);
    assert_eq!(f.blocks(cx)[0], BlockState::Both(Side::Right));
    let text = f.text(cx).unwrap();
    assert!(text.starts_with("a\nB2\nB1\nc\n"), "{text}");
}

#[gpui_kit::test]
fn cmd_s_saves_when_every_conflict_is_chosen(cx: &mut TestAppContext) {
    let f = two_conflicts(cx);
    let before = f.on_disk("two.txt");
    f.press(cx, "secondary-s");
    assert_eq!(f.on_disk("two.txt"), before);
    let [left, ..] = TAKE_KEYS;
    f.press(cx, "alt-down");
    f.press(cx, left);
    f.press(cx, "alt-down");
    f.press(cx, left);
    f.press(cx, "secondary-s");
    assert_eq!(f.on_disk("two.txt"), "a\nB1\nc\nd\ne\nF1\ng\n");
}

/// 200 lines; line 50 becomes 21 lines here and 1 line on the server.
fn long_conflict(cx: &mut TestAppContext) -> Fixture {
    let lines = |middle: &str| {
        let mut text = String::new();
        for i in 0..200 {
            match i {
                50 => text.push_str(middle),
                _ => text.push_str(&format!("line {i}\n")),
            }
        }
        text
    };
    let mine: String = (0..21).map(|i| format!("mine {i}\n")).collect();
    let f = open_diverged(
        cx,
        "long.txt",
        &lines("line 50\n"),
        &lines("theirs\n"),
        &lines(&mine),
    );
    common::resize(cx, f.handle, 1200., 700.);
    f.click(cx, "operation-resolve");
    f
}

impl Fixture {
    fn scroll(&self, cx: &mut TestAppContext, id: &'static str, pixels: f32) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(pixels),
            ));
            window.scroll(id, delta, cx);
        })
        .unwrap();
        cx.run_until_parked();
        // The others take their new place at the next layout.
        self.label(cx, "conflict-editor");
        cx.run_until_parked();
        self.label(cx, "conflict-editor");
    }

    fn top_rows(&self, cx: &mut TestAppContext) -> [f64; 3] {
        cx.read(|cx| self.view.read(cx).conflict_top_rows(cx))
            .unwrap()
    }
}

#[gpui_kit::test]
fn scrolling_one_column_scrolls_the_others(cx: &mut TestAppContext) {
    let f = long_conflict(cx);
    // Past the conflict on the left: 20 lines further down than on the right.
    f.scroll(cx, "conflict-left", -3000.);
    let [left, middle, right] = f.top_rows(cx);
    assert!(left > 80., "{left}");
    assert!((right - (left - 20.)).abs() < 0.5, "{left} {right}");
    assert!((middle - right).abs() < 0.5, "{middle} {right}");
    // And back from the right.
    f.scroll(cx, "conflict-right", 1500.);
    let [left, _, right] = f.top_rows(cx);
    let expected = match right < 50. {
        true => right,
        false => right + 20.,
    };
    assert!((left - expected).abs() < 0.5, "{left} {right}");
}

#[gpui_kit::test]
fn the_text_of_a_read_only_side_is_copied(cx: &mut TestAppContext) {
    let fixture = open(cx, &["README.md"]);
    fixture.click(cx, ("unstaged-file", 0usize));
    fixture.click(cx, "conflict-left");
    fixture.press(cx, "secondary-a");
    fixture.press(cx, "secondary-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("a\nmine\nc\n"));
}

const MIXED: [&str; 3] = [
    "a\nb\nc\nd\ne\nf\ng\nh\n",
    "a\nB2\nc\nd\ne\nF theirs\ng\nH2\n",
    "a\nB1\nc\nD mine\ne\nf\ng\nH1\n",
];

#[gpui_kit::test]
fn a_column_gives_its_side_for_the_conflicts_left(cx: &mut TestAppContext) {
    let [base, theirs, mine] = MIXED;
    let f = open_diverged(cx, "mixed.txt", base, theirs, mine);
    common::resize(cx, f.handle, 1400., 700.);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-right", 0usize));
    f.click(cx, "take-all-left");
    f.click(cx, "take-open-conflicts");
    // The choice made before stays, and so does what only the server changed.
    let expected = "a\nB2\nc\nD mine\ne\nF theirs\ng\nH1\n";
    assert_eq!(f.text(cx).as_deref(), Some(expected));
    f.press(cx, "secondary-s");
    assert_eq!(f.on_disk("mixed.txt"), expected);
}

#[gpui_kit::test]
fn a_column_gives_its_whole_file_and_one_undo_takes_it_back(cx: &mut TestAppContext) {
    let [base, theirs, mine] = MIXED;
    let f = open_diverged(cx, "mixed.txt", base, theirs, mine);
    common::resize(cx, f.handle, 1400., 700.);
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-take-left", 0usize));
    let before = (f.text(cx), f.blocks(cx));
    f.click(cx, "take-all-right");
    f.click(cx, "take-whole-file");
    assert_eq!(f.text(cx).as_deref(), Some(theirs));
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Right); 2]);
    // Nothing is written before the save.
    assert!(f.on_disk("mixed.txt").contains("<<<<<<<"));
    f.click(cx, "conflict-result");
    f.press(cx, "secondary-z");
    assert_eq!((f.text(cx), f.blocks(cx)), before);
}

fn partly_simple(cx: &mut TestAppContext) -> Fixture {
    let f = open_diverged(
        cx,
        "simple.txt",
        "sum(a, b)\n\nlet x = 1;\n\nend(c)\n",
        "sum(a, b)?\n\nlet x = 3;\n\nend(c)?\n",
        "sum(a, b, more)\n\nlet x = 2;\n\nend(c, last)\n",
    );
    common::resize(cx, f.handle, 1400., 700.);
    f.click(cx, "operation-resolve");
    f
}

#[gpui_kit::test]
fn the_wand_is_only_on_simple_conflicts(cx: &mut TestAppContext) {
    let f = partly_simple(cx);
    assert!(f.label(cx, ("conflict-simple", 0usize)).is_some());
    assert_eq!(f.label(cx, ("conflict-simple", 1usize)), None);
    f.click(cx, ("conflict-simple", 2usize));
    let expected = [BlockState::Open, BlockState::Open, BlockState::Merged];
    assert_eq!(f.blocks(cx), expected);
    assert!(f.text(cx).unwrap().ends_with("end(c, last)?\n"));
}

#[gpui_kit::test]
fn every_simple_conflict_is_resolved_at_once_and_nothing_is_saved(cx: &mut TestAppContext) {
    let f = partly_simple(cx);
    let button = f.label(cx, "conflict-merge-simple");
    assert_eq!(button.as_deref(), Some("Resolve the 2 Simple Ones"));
    f.click(cx, "conflict-merge-simple");
    let expected = [BlockState::Merged, BlockState::Open, BlockState::Merged];
    assert_eq!(f.blocks(cx), expected);
    let button = f.label(cx, "conflict-merge-simple");
    assert_eq!(button.as_deref(), Some("No Simple Conflict"));
    assert!(f.on_disk("simple.txt").contains("<<<<<<<"));
    // One undo takes both back.
    f.click(cx, "conflict-result");
    f.press(cx, "secondary-z");
    assert_eq!(f.blocks(cx), [BlockState::Open; 3]);
}

#[gpui_kit::test]
fn a_key_resolves_the_current_conflict_when_it_is_simple(cx: &mut TestAppContext) {
    let f = partly_simple(cx);
    let key = if cfg!(target_os = "macos") {
        "alt-cmd-r"
    } else {
        "alt-r"
    };
    f.press(cx, key);
    // The next one is not simple: the key does nothing.
    f.press(cx, "alt-down");
    let at = cx.read(|cx| f.view.read(cx).current_conflict(cx));
    f.press(cx, key);
    let blocks = f.blocks(cx);
    assert_eq!(
        blocks.iter().filter(|b| **b == BlockState::Merged).count(),
        1
    );
    assert_eq!((at, blocks[1]), (Some(1), BlockState::Open));
}

/// A conflict, then a change of each side alone.
fn with_changes(cx: &mut TestAppContext) -> Fixture {
    let base = "a\nb\nc\nd\ne\nf\ng\n";
    let theirs = "a\nB2\nc\nd\ne\nF theirs\ng\n";
    let mine = "a\nB1\nc\nD mine\ne\nf\ng\n";
    let f = open_diverged(cx, "list.txt", base, theirs, mine);
    f.click(cx, "operation-resolve");
    f
}

#[gpui_kit::test]
fn a_change_merged_by_itself_leaves_the_result_and_comes_back(cx: &mut TestAppContext) {
    let f = with_changes(cx);
    assert_eq!(
        f.text(cx).as_deref(),
        Some("a\nb\nc\nD mine\ne\nF theirs\ng\n")
    );
    f.click(cx, ("conflict-change", 1usize));
    let without = "a\nb\nc\nD mine\ne\nf\ng\n";
    assert_eq!(f.text(cx).as_deref(), Some(without));
    f.click(cx, ("conflict-change", 1usize));
    f.click(cx, ("conflict-change", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("a\nb\nc\nd\ne\nF theirs\ng\n"));
    assert_eq!(f.blocks(cx), [BlockState::Open]);
}

#[gpui_kit::test]
fn the_buttons_stand_beside_the_text(cx: &mut TestAppContext) {
    let f = with_changes(cx);
    let bounds = |cx: &mut TestAppContext, id: ElementId| {
        cx.update_window(f.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).bounds()
        })
        .unwrap()
    };
    let left = bounds(cx, "conflict-left".into());
    let result = bounds(cx, "conflict-result".into());
    let right = bounds(cx, "conflict-right".into());
    let take_left = bounds(cx, ("conflict-take-left", 0usize).into());
    assert!(take_left.left() >= left.right() && take_left.right() <= result.left());
    for id in ["conflict-take-right", "conflict-both"] {
        let button = bounds(cx, (id, 0usize).into());
        assert!(button.left() >= result.right() && button.right() <= right.left());
    }
}

#[gpui_kit::test]
fn the_menu_of_a_block_keeps_the_original_or_waits_again(cx: &mut TestAppContext) {
    let f = with_changes(cx);
    let menu = |cx: &mut TestAppContext, column, row| {
        cx.read(|cx| f.view.read(cx).gestures_at(column, row, cx))
    };
    let labels: Vec<_> = menu(cx, None, 1)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(
        labels,
        [
            "Take this block from the left",
            "Take this block from the right",
            "Take both sides, one after the other",
            "Keep the Original"
        ]
    );
    let act = |cx: &mut TestAppContext, gesture| {
        cx.update_window(f.handle, |_, window, cx| {
            f.view
                .update(cx, |view, cx| view.change_block(gesture, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    };
    act(cx, Gesture::Choose(0, Choice::Original));
    assert_eq!(f.blocks(cx), [BlockState::Original]);
    let last = menu(cx, Some(Side::Left), 1).pop().unwrap();
    assert_eq!(last.0, "Choose Again");
    act(cx, last.1);
    assert_eq!(f.blocks(cx), [BlockState::Open]);
    // The change of a side shows in its column and in the result, not in the other one.
    assert_eq!(menu(cx, Some(Side::Left), 3).len(), 1);
    assert_eq!(menu(cx, None, 3)[0].0, "Take This Change Out");
    assert!(menu(cx, Some(Side::Right), 3).is_empty());
    assert!(menu(cx, None, 0).is_empty());
}

/// A conflict of several lines on each side, after a change that only the left made.
fn with_lines(cx: &mut TestAppContext) -> Fixture {
    let base = "z\na\nb\nc\n";
    let theirs = "z\na\nR1\nR2\nc\n";
    let mine = "new\nz\na\nL1\nL2\nL3\nc\n";
    let f = open_diverged(cx, "list.txt", base, theirs, mine);
    f.click(cx, "operation-resolve");
    f
}

#[gpui_kit::test]
fn the_number_of_a_line_takes_it(cx: &mut TestAppContext) {
    let f = with_lines(cx);
    assert_eq!(
        f.label(cx, ("conflict-line-left", 4usize)).as_deref(),
        Some("Take line 5")
    );
    // Only the lines of the conflict have a button.
    assert_eq!(f.label(cx, ("conflict-line-left", 2usize)), None);
    f.click(cx, ("conflict-line-right", 3usize));
    f.click(cx, ("conflict-line-left", 4usize));
    assert_eq!(f.text(cx).as_deref(), Some("new\nz\na\nL2\nR2\nc\n"));
    assert_eq!(f.blocks(cx), [BlockState::Lines(Side::Left)]);
    assert_eq!(
        f.label(cx, ("conflict-line-left", 4usize)).as_deref(),
        Some("Leave line 5 out")
    );
    f.click(cx, ("conflict-both", 0usize));
    assert_eq!(f.text(cx).as_deref(), Some("new\nz\na\nR2\nL2\nc\n"));
    f.click(cx, ("conflict-line-right", 3usize));
    f.click(cx, ("conflict-line-left", 4usize));
    assert_eq!(f.blocks(cx), [BlockState::Open]);
}

#[gpui_kit::test]
fn undo_goes_back_line_by_line(cx: &mut TestAppContext) {
    let f = with_lines(cx);
    f.click(cx, ("conflict-line-left", 3usize));
    f.click(cx, ("conflict-line-left", 5usize));
    f.click(cx, "conflict-result");
    f.press(cx, "secondary-z");
    assert_eq!(f.text(cx).as_deref(), Some("new\nz\na\nL1\nc\n"));
    assert_eq!(f.blocks(cx), [BlockState::Lines(Side::Left)]);
    let second = f.label(cx, ("conflict-line-left", 5usize));
    assert_eq!(second.as_deref(), Some("Take line 6"));
    f.press(cx, "secondary-z");
    assert_eq!(f.blocks(cx), [BlockState::Open]);
}

#[gpui_kit::test]
fn the_menu_takes_a_line_or_the_ones_selected(cx: &mut TestAppContext) {
    let f = with_lines(cx);
    let menu = |cx: &mut TestAppContext| {
        cx.read(|cx| f.view.read(cx).gestures_at(Some(Side::Left), 4, cx))
    };
    assert_eq!(menu(cx)[0].0, "Take This Line");
    assert_eq!(menu(cx)[1].0, "Take this block from the left");
    f.click(cx, "conflict-left");
    f.press(cx, "secondary-a");
    let (label, gesture) = menu(cx).remove(1);
    assert_eq!(label, "Take the Selected Lines (4 to 6)");
    cx.update_window(f.handle, |_, window, cx| {
        f.view
            .update(cx, |view, cx| view.change_block(gesture, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.blocks(cx), [BlockState::Taken(Side::Left)]);
    assert_eq!(menu(cx)[0].0, "Leave This Line Out");
}

#[gpui_kit::test]
fn the_original_takes_the_place_of_the_result(cx: &mut TestAppContext) {
    let f = with_lines(cx);
    let title = |cx: &mut TestAppContext| f.label(cx, "conflict-result-title").unwrap();
    f.click(cx, ("conflict-line-left", 3usize));
    let chosen = f.text(cx);
    f.click(cx, "conflict-show-original");
    assert_eq!(title(cx), "Original");
    f.click(cx, "conflict-result");
    f.press(cx, "secondary-a");
    f.press(cx, "x");
    f.press(cx, "secondary-c");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("z\na\nb\nc\n"));
    // Nothing is lost on the way back.
    f.click(cx, "conflict-show-result");
    assert_eq!(title(cx), "Result");
    assert_eq!(f.text(cx), chosen);
    // A choice shows in the result.
    f.click(cx, "conflict-show-original");
    f.click(cx, ("conflict-take-right", 0usize));
    assert_eq!(title(cx), "Result");
    assert_eq!(f.text(cx).as_deref(), Some("new\nz\na\nR1\nR2\nc\n"));
}

#[gpui_kit::test]
fn the_original_faces_the_two_sides(cx: &mut TestAppContext) {
    let f = long_conflict(cx);
    f.scroll(cx, "conflict-left", -3000.);
    f.click(cx, "conflict-show-original");
    let [left, middle, right] = f.top_rows(cx);
    assert!((middle - (left - 20.)).abs() < 0.5, "{left} {middle}");
    assert!((right - middle).abs() < 0.5, "{middle} {right}");
    f.scroll(cx, "conflict-result", 500.);
    let [left, middle, _] = f.top_rows(cx);
    assert!((middle - (left - 20.)).abs() < 0.5, "{left} {middle}");
    f.click(cx, "conflict-show-result");
    let [left, middle, _] = f.top_rows(cx);
    assert!((middle - (left - 20.)).abs() < 0.5, "{left} {middle}");
}
