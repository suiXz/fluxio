//! Several uncommitted files chosen together.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::ChangeArea::{Staged, Unstaged};
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, TestAppContext,
};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

const SHIFT: Modifiers = Modifiers {
    platform: false,
    control: false,
    alt: false,
    shift: true,
    function: false,
};

/// `a.txt` to `d.txt` changed, `new/n.txt` new, `s.txt` and `t.txt` staged; the panel is open.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    let names = ["a.txt", "b.txt", "c.txt", "d.txt", "s.txt", "t.txt"];
    for name in names {
        write(&repo, name, "1\n");
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    for name in names {
        write(&repo, name, &format!("{name}\n"));
    }
    git(&repo, &["add", "s.txt", "t.txt"]);
    write(&repo, "new/n.txt", "new\n");
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    let fixture = Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    };
    fixture.click(cx, "working-row", Modifiers::default());
    fixture
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, keys: Modifiers) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.change_modifiers(keys, cx);
            window.click(id, cx);
            window.change_modifiers(Modifiers::default(), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn plain(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.click(cx, id, Modifiers::default());
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(key, cx))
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

    /// Opens the right-click menu of an element, then chooses an entry.
    fn choose(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, entry: &str) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        self.settle(cx);
    }

    /// Lets git end, then reads the files again.
    fn settle(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(60));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn counts(&self, cx: &mut TestAppContext) -> (usize, usize) {
        cx.update(|cx| {
            let view = self.view.read(cx);
            (
                view.chosen_file_count(Unstaged),
                view.chosen_file_count(Staged),
            )
        })
    }

    fn open_file(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| self.view.read(cx).diff_path().map(str::to_owned))
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.repo, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }
}

#[gpui_kit::test]
fn clicks_choose_files_in_one_group_and_show_the_last_one(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let more = cx.update(|cx| Modifiers::secondary_key(cx));
    fixture.plain(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.counts(cx), (1, 0));
    assert_eq!(fixture.label(cx, "unstaged-chosen"), None, "one file alone");
    fixture.click(cx, ("unstaged-file", 2usize), more);
    assert_eq!(fixture.counts(cx), (2, 0));
    assert_eq!(fixture.open_file(cx).as_deref(), Some("c.txt"));
    assert_eq!(
        fixture.label(cx, "unstaged-chosen").as_deref(),
        Some("2 files")
    );
    fixture.click(cx, ("unstaged-file", 4usize), SHIFT);
    assert_eq!(fixture.counts(cx), (3, 0));
    assert_eq!(fixture.open_file(cx).as_deref(), Some("new/n.txt"));
    fixture.click(cx, ("staged-file", 1usize), more);
    assert_eq!(fixture.counts(cx), (0, 1), "the other group starts again");
}

#[gpui_kit::test]
fn shift_and_the_arrows_choose_more_files(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.plain(cx, ("unstaged-file", 1usize));
    fixture.press(cx, "shift-down");
    fixture.press(cx, "shift-down");
    assert_eq!(fixture.counts(cx), (3, 0));
    assert_eq!(fixture.open_file(cx).as_deref(), Some("d.txt"));
    fixture.press(cx, "shift-up");
    assert_eq!(fixture.counts(cx), (2, 0));
    // From the graph too, once the diff is closed; then the files are let go.
    fixture.press(cx, "escape");
    fixture.press(cx, "shift-down");
    assert_eq!(fixture.counts(cx), (3, 0));
    fixture.press(cx, "escape");
    fixture.press(cx, "escape");
    assert_eq!(fixture.counts(cx), (0, 0));
}

#[gpui_kit::test]
fn the_bar_stages_then_unstages_the_chosen_files(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.plain(cx, ("unstaged-file", 0usize));
    fixture.click(cx, ("unstaged-file", 1usize), SHIFT);
    fixture.plain(cx, "stage-chosen");
    fixture.settle(cx);
    let staged = ["M  a.txt", "M  b.txt", " M c.txt"];
    assert_eq!(fixture.status()[..3], staged);
    assert_eq!(fixture.counts(cx), (0, 0), "they left the group");

    fixture.plain(cx, ("staged-file", 0usize));
    fixture.click(cx, ("staged-file", 3usize), SHIFT);
    assert_eq!(fixture.label(cx, "discard-chosen"), None);
    fixture.plain(cx, "unstage-chosen");
    fixture.settle(cx);
    assert!(fixture.status().iter().all(|line| !line.starts_with('M')));
}

#[gpui_kit::test]
fn the_chosen_files_are_stashed_alone_then_popped(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.plain(cx, ("unstaged-file", 3usize));
    fixture.click(cx, ("unstaged-file", 4usize), SHIFT);
    fixture.plain(cx, "stash-chosen");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Stash 2 files")
    );
    assert_eq!(
        fixture.label(cx, "prompt-list").as_deref(),
        Some("d.txt\nnew/n.txt")
    );
    assert_eq!(
        fixture.label(cx, "prompt-text").as_deref(),
        Some("The other files do not move, and the 2 staged ones stay staged.")
    );
    fixture.plain(cx, "prompt-confirm");
    let left = [" M a.txt", " M b.txt", " M c.txt", "M  s.txt", "M  t.txt"];
    assert_eq!(fixture.status(), left);
    assert_eq!(
        fixture.label(cx, ("notification-text", 0usize)).as_deref(),
        Some("2 files put aside.")
    );
    // The message brings back this stash, whatever came after it.
    write(&fixture.repo, "z.txt", "z\n");
    git(&fixture.repo, &["stash", "push", "-q", "-u", "z.txt"]);
    fixture.plain(cx, ("notification-pop", 0usize));
    fixture.settle(cx);
    let status = fixture.status();
    assert!(status.contains(&" M d.txt".to_owned()), "{status:?}");
    assert!(status.contains(&"?? new/n.txt".to_owned()), "{status:?}");
    assert!(!fixture.repo.join("z.txt").exists());
}

#[gpui_kit::test]
fn a_file_staged_in_part_is_said_to_go_whole(cx: &mut TestAppContext) {
    let fixture = open(cx);
    write(&fixture.repo, "s.txt", "more\n");
    fixture.settle(cx);
    // a, b, c, d, new/n, then s.
    fixture.choose(cx, ("unstaged-file", 5usize), "Stash…");
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert_eq!(
        text,
        "The other files do not move, and the staged one stays staged.\n\
         s.txt is staged in part: it goes whole."
    );
    fixture.press(cx, "enter");
    fixture.settle(cx);
    let status = fixture.status();
    assert!(status.iter().all(|line| !line.ends_with("s.txt")));
    assert!(status.contains(&"M  t.txt".to_owned()));
}

#[gpui_kit::test]
fn a_renamed_file_is_stashed_with_its_old_name(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.repo, &["reset", "-q", "--hard"]);
    git(&fixture.repo, &["mv", "a.txt", "z.txt"]);
    fixture.settle(cx);
    fixture.choose(cx, ("staged-file", 0usize), "Stash…");
    assert_eq!(fixture.label(cx, "prompt-list").as_deref(), Some("z.txt"));
    fixture.plain(cx, "prompt-confirm");
    fixture.settle(cx);
    assert_eq!(fixture.status(), ["?? new/n.txt"]);
    assert!(fixture.repo.join("a.txt").exists());
}

#[gpui_kit::test]
fn the_menu_acts_on_the_selection_or_on_the_file_under_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.plain(cx, ("unstaged-file", 0usize));
    fixture.click(cx, ("unstaged-file", 1usize), SHIFT);
    fixture.choose(cx, ("unstaged-file", 2usize), "Stage");
    assert_eq!(fixture.status()[..3], [" M a.txt", " M b.txt", "M  c.txt"]);
    assert_eq!(fixture.counts(cx), (2, 0));
    fixture.choose(cx, ("unstaged-file", 1usize), "Stage 2 files");
    assert_eq!(fixture.status()[..2], ["M  a.txt", "M  b.txt"]);
}

#[gpui_kit::test]
fn the_chosen_files_are_only_discarded_once_confirmed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.plain(cx, ("unstaged-file", 3usize));
    fixture.click(cx, ("unstaged-file", 4usize), SHIFT);
    fixture.plain(cx, "discard-chosen");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Discard the unstaged changes of 2 files?")
    );
    assert_eq!(fixture.status().len(), 7);
    fixture.plain(cx, "prompt-confirm");
    fixture.settle(cx);
    assert_eq!(fixture.status().len(), 5);
    assert!(!fixture.repo.join("new/n.txt").exists());
}

/// New files in `src/ui/table` and in `src`, shown in their folders.
fn open_in_folders(cx: &mut TestAppContext) -> Fixture {
    let fixture = open(cx);
    common::resize(cx, fixture.handle, 1200., 1200.);
    for path in ["src/ui/table/cell.rs", "src/ui/table/row.rs", "src/main.rs"] {
        write(&fixture.repo, path, "new\n");
    }
    fixture.settle(cx);
    fixture.plain(cx, "files-as-tree");
    fixture
}

/// Position of `path` among the files not staged yet.
fn unstaged(path: &str) -> (&'static str, usize) {
    let files = [
        "a.txt",
        "b.txt",
        "c.txt",
        "d.txt",
        "new/n.txt",
        "src/main.rs",
        "src/ui/table/cell.rs",
        "src/ui/table/row.rs",
    ];
    let place = files.iter().position(|file| *file == path);
    ("unstaged-file", place.unwrap())
}

#[gpui_kit::test]
fn a_folder_of_the_tree_stages_and_unstages_its_files(cx: &mut TestAppContext) {
    let fixture = open_in_folders(cx);
    assert_eq!(
        fixture.label(cx, "unstaged-folder:src").as_deref(),
        Some("src, 3 files")
    );
    assert_eq!(fixture.label(cx, "unstaged-folder:src/ui"), None, "one row");
    fixture.plain(cx, "stage-folder:src/ui/table");
    fixture.settle(cx);
    let staged = ["A  src/ui/table/cell.rs", "A  src/ui/table/row.rs"];
    let status = fixture.status();
    assert!(staged.iter().all(|line| status.iter().any(|s| s == line)));
    assert!(status.iter().any(|line| line == "?? src/main.rs"));
    fixture.plain(cx, "unstage-folder:src/ui/table");
    fixture.settle(cx);
    assert!(!fixture.status().iter().any(|line| line.starts_with('A')));
}

#[gpui_kit::test]
fn a_range_follows_the_tree_without_the_folded_folders(cx: &mut TestAppContext) {
    let fixture = open_in_folders(cx);
    // Folders first: new/n.txt, then src/ui/table, then src/main.rs.
    fixture.plain(cx, unstaged("new/n.txt"));
    fixture.click(cx, unstaged("src/main.rs"), SHIFT);
    assert_eq!(fixture.counts(cx), (4, 0));
    fixture.plain(cx, "unstaged-folder:src/ui/table");
    assert_eq!(fixture.counts(cx), (2, 0), "none is chosen out of sight");
    fixture.plain(cx, unstaged("new/n.txt"));
    fixture.click(cx, unstaged("src/main.rs"), SHIFT);
    assert_eq!(fixture.counts(cx), (2, 0));
}

#[gpui_kit::test]
fn arrows_go_through_the_files_and_fold_their_folders(cx: &mut TestAppContext) {
    let fixture = open_in_folders(cx);
    fixture.plain(cx, unstaged("new/n.txt"));
    fixture.press(cx, "down");
    assert_eq!(
        fixture.open_file(cx).as_deref(),
        Some("src/ui/table/cell.rs")
    );
    assert_eq!(fixture.counts(cx), (1, 0));
    fixture.press(cx, "left");
    assert_eq!(fixture.label(cx, unstaged("src/ui/table/cell.rs")), None);
    fixture.press(cx, "right");
    assert!(
        fixture
            .label(cx, unstaged("src/ui/table/cell.rs"))
            .is_some()
    );
    fixture.press(cx, "left");
    fixture.press(cx, "down");
    assert_eq!(fixture.open_file(cx).as_deref(), Some("src/main.rs"));
    fixture.press(cx, "up");
    assert_eq!(fixture.open_file(cx).as_deref(), Some("new/n.txt"));
    fixture.plain(cx, "files-as-list");
    fixture.press(cx, "up");
    assert_eq!(fixture.open_file(cx).as_deref(), Some("d.txt"));
}

#[gpui_kit::test]
fn a_folder_is_discarded_after_a_question(cx: &mut TestAppContext) {
    let fixture = open_in_folders(cx);
    fixture.choose(cx, "unstaged-folder:src", "Discard…");
    fixture.plain(cx, "prompt-confirm");
    fixture.settle(cx);
    let status = fixture.status();
    assert!(!status.iter().any(|line| line.contains("src/")));
    assert!(status.iter().any(|line| line.contains("new/n.txt")));
}
