mod common;

use std::path::{Path, PathBuf};

use common::{choose_in_menu, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_testkit::git;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

const TITLE: &str = "Export as Patch…";

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

impl Fixture {
    /// Three commits, then a.txt staged, b.txt changed and c.txt new.
    fn open(cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        for (name, title) in [("a", "First"), ("b", "Second"), ("d", "Third: a/b")] {
            std::fs::write(repo.join(format!("{name}.txt")), "one\n").unwrap();
            git(&repo, &["add", "."]);
            git(&repo, &["commit", "-q", "-m", title]);
        }
        std::fs::write(repo.join("a.txt"), "two\n").unwrap();
        git(&repo, &["add", "."]);
        std::fs::write(repo.join("b.txt"), "two\n").unwrap();
        std::fs::write(repo.join("c.txt"), "new\n").unwrap();
        let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
        let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
        cx.update(common::with_git);
        cx.update(fluxio_app::git_choice::search_again);
        cx.run_until_parked();
        common::resize(cx, handle, 1400., 900.);
        Self { dir, handle, view }
    }

    fn repo(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn choose(&self, cx: &mut TestAppContext, target: impl Into<ElementId>, label: &str) {
        let target = target.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(target, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id);
            found.and_then(|found| found.label().map(str::to_owned))
        })
        .unwrap()
    }

    fn rows(&self, cx: &mut TestAppContext) -> Vec<String> {
        (0..20usize)
            .map_while(|i| self.label(cx, ("export-row", i)))
            .collect()
    }

    /// Presses "Save…" and answers with `file`; what is offered as a name.
    fn save(&self, cx: &mut TestAppContext, file: &Path) -> String {
        self.click(cx, "prompt-confirm");
        cx.simulate_new_path_selection(|_| Some(file.to_path_buf()));
        cx.run_until_parked();
        std::fs::read_to_string(file).unwrap()
    }
}

#[gpui_kit::test]
fn a_commit_is_written_in_a_file(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    fixture.choose(cx, ("commit-row", 0usize), TITLE);
    let rows = fixture.rows(cx);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].starts_with("Third: a/b, "));
    assert_eq!(fixture.label(cx, "export-single"), None);
    let patch = fixture.save(cx, &fixture.dir.path().join("x.patch"));
    assert!(patch.contains("Subject: [PATCH] Third: a/b"));
    assert_eq!(fixture.rows(cx), [""; 0], "the window is closed");
}

#[gpui_kit::test]
fn several_commits_are_listed_from_the_oldest_and_go_in_one_file_or_more(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            fixture.view.update(cx, |view, cx| {
                view.select_row(0, cx);
                view.toggle_row(1, cx);
            })
        });
        cx.run_until_parked();
        fixture.choose(cx, ("commit-row", 0usize), TITLE);
    };
    open(cx);
    let rows = fixture.rows(cx);
    assert!(rows[0].starts_with("Second, ") && rows[1].starts_with("Third: a/b, "));
    let patch = fixture.save(cx, &fixture.dir.path().join("x.patch"));
    assert!(patch.find("Second").unwrap() < patch.find("Third").unwrap());
    open(cx);
    assert!(fixture.label(cx, "export-copy").is_some());
    fixture.click(cx, ("export-single-box", 0usize));
    assert_eq!(fixture.label(cx, "export-copy"), None);
    let folder = fixture.dir.path().join("patches");
    std::fs::create_dir(&folder).unwrap();
    fixture.click(cx, "prompt-confirm");
    let answer = folder.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![answer]));
    cx.run_until_parked();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
}

#[gpui_kit::test]
fn the_uncommitted_changes_are_chosen_then_copied(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    fixture.choose(cx, "working-row", TITLE);
    assert_eq!(fixture.rows(cx), ["M a.txt", "M b.txt", "A c.txt"]);
    fixture.click(cx, "export-second");
    assert_eq!(fixture.rows(cx), ["M a.txt"]);
    fixture.click(cx, "export-third");
    assert_eq!(fixture.rows(cx), ["M b.txt", "A c.txt"]);
    fixture.click(cx, "export-copy");
    let copied = cx.update(|cx| cx.read_from_clipboard()).unwrap();
    let copied = copied.text().unwrap();
    assert!(copied.contains("b.txt") && copied.contains("c.txt") && !copied.contains("a.txt"));
    let status = git(&fixture.repo(), &["status", "--short"]);
    assert_eq!(status, "M  a.txt\n M b.txt\n?? c.txt", "nothing is staged");
}

#[gpui_kit::test]
fn a_file_is_exported_alone_or_with_the_others_of_its_commit(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.select_working(cx)));
    cx.run_until_parked();
    fixture.choose(cx, ("unstaged-file", 0usize), TITLE);
    assert_eq!(fixture.rows(cx), ["M b.txt"]);
    assert_eq!(fixture.label(cx, "export-first"), None, "no choice");
    let patch = fixture.save(cx, &fixture.dir.path().join("b.patch"));
    assert!(patch.contains("+two") && !patch.contains("c.txt"));
    git(&fixture.repo(), &["add", "."]);
    git(&fixture.repo(), &["commit", "-q", "-m", "All"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.select_row(0, cx)));
    cx.run_until_parked();
    fixture.choose(cx, ("detail-file", 1usize), TITLE);
    assert_eq!(fixture.rows(cx), ["M b.txt"]);
    fixture.click(cx, "export-second");
    assert_eq!(fixture.rows(cx).len(), 3);
    let patch = fixture.save(cx, &fixture.dir.path().join("all.patch"));
    assert!(patch.contains("a.txt") && patch.contains("c.txt"));
    fixture.click(cx, ("detail-file", 0usize));
    choose_in_menu(cx, fixture.handle, "diff-display", TITLE);
    assert_eq!(fixture.rows(cx), ["M a.txt"]);
}

#[gpui_kit::test]
fn a_stash_is_exported_and_a_merge_is_not(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let repo = fixture.repo();
    git(&repo, &["stash", "-u", "-q"]);
    git(&repo, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    std::fs::write(repo.join("e.txt"), "e\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "Side"]);
    git(&repo, &["merge", "-q", "--no-edit", "main"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    let row = |cx: &mut TestAppContext, merge: bool| {
        cx.update(|cx| {
            let snapshot = fixture.view.read(cx).snapshot().unwrap();
            let stash = snapshot.refs.iter().find(|r| r.name.starts_with("stash"));
            let stash = &stash.unwrap().target;
            let head = snapshot.head.target().unwrap();
            let wanted = if merge { head } else { stash };
            let found = snapshot.commits.iter().position(|c| &c.id == wanted);
            found.unwrap()
        })
    };
    let stash = row(cx, false);
    fixture.choose(cx, ("commit-row", stash), TITLE);
    assert_eq!(fixture.rows(cx), ["M a.txt", "M b.txt", "A c.txt"]);
    let patch = fixture.save(cx, &fixture.dir.path().join("stash.patch"));
    assert!(patch.contains("b/c.txt"));
    let merge = row(cx, true);
    fixture.choose(
        cx,
        ("commit-row", merge),
        "Export as Patch… — a merge has no patch",
    );
    assert_eq!(fixture.rows(cx), [""; 0]);
}
