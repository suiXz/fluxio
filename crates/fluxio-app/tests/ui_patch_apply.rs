mod common;

use std::path::PathBuf;

use common::open_repo;
use fluxio_app::ui::actions::{OpenPatch, UndoLast};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::OperationKind;
use fluxio_testkit::git;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

impl Fixture {
    /// One commit; `two.patch`, of two others made elsewhere, and `all.diff`, of their changes.
    fn open(cx: &mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Dana"]);
        git(&repo, &["config", "user.email", "dana@example.test"]);
        let commit = |title: &str| {
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", title]);
        };
        std::fs::write(repo.join("a.txt"), LINES).unwrap();
        commit("First");
        git(&repo, &["switch", "-q", "-c", "other"]);
        std::fs::write(repo.join("a.txt"), LINES.replace('5', "five")).unwrap();
        commit("Say five");
        std::fs::write(repo.join("n.txt"), "new\n").unwrap();
        commit("Add a file");
        let patch = git(&repo, &["format-patch", "--stdout", "main"]);
        std::fs::write(dir.path().join("two.patch"), patch + "\n").unwrap();
        let diff = git(&repo, &["diff", "main"]);
        std::fs::write(dir.path().join("all.diff"), diff + "\n").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "Hello\n").unwrap();
        git(&repo, &["switch", "-q", "main"]);
        git(&repo, &["branch", "-q", "-D", "other"]);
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

    /// Opens the window on a file next to the repository.
    fn show(&self, cx: &mut TestAppContext, name: &str) {
        let file = self.dir.path().join(name);
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.open_patch(file, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn act(&self, cx: &mut TestAppContext, action: Box<dyn gpui_kit::Action>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_action(action, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn status(&self) -> String {
        git(&self.repo(), &["status", "--short", "-uall"])
    }

    fn log(&self) -> String {
        git(&self.repo(), &["log", "--format=%s"])
    }

    fn said(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, ("notification-title", 0usize))
    }

    /// The operation git is in, as the application sees it.
    fn operation(&self, cx: &mut TestAppContext) -> Option<OperationKind> {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            snapshot.operation.as_ref().map(|o| o.kind)
        })
    }
}

#[gpui_kit::test]
fn the_commits_of_a_patch_are_made_then_undone(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    fixture.act(cx, Box::new(OpenPatch));
    let file = fixture.dir.path().join("two.patch");
    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    cx.run_until_parked();
    let rows = ["Say five, 1 file, +1 −1", "Add a file, 1 file, +1 −0"];
    assert_eq!(fixture.rows(cx), rows);
    let fit = fixture.label(cx, "patch-fit");
    assert_eq!(fit.as_deref(), Some("Applies without any conflict."));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.log(), "Add a file\nSay five\nFirst");
    assert_eq!(fixture.said(cx).as_deref(), Some("Patch applied"));
    fixture.act(cx, Box::new(UndoLast));
    assert_eq!(
        (fixture.log(), fixture.status()),
        ("First".into(), String::new())
    );
}

#[gpui_kit::test]
fn only_the_files_change_then_come_back(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    fixture.show(cx, "two.patch");
    fixture.click(cx, "patch-files");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(
        (fixture.log(), fixture.status()),
        ("First".into(), " M a.txt\n?? n.txt".into())
    );
    fixture.act(cx, Box::new(UndoLast));
    assert_eq!(fixture.status(), "");
    fixture.show(cx, "all.diff");
    assert_eq!(fixture.rows(cx), ["M a.txt", "A n.txt"]);
    assert_eq!(fixture.label(cx, "patch-files"), None, "nothing to choose");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.status(), " M a.txt\n?? n.txt");
}

#[gpui_kit::test]
fn a_conflict_is_foretold_then_waits_in_the_banner(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let repo = fixture.repo();
    std::fs::write(repo.join("a.txt"), LINES.replace('5', "cinq")).unwrap();
    git(&repo, &["commit", "-q", "-a", "-m", "Cinq"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    fixture.show(cx, "two.patch");
    let fit = fixture.label(cx, "patch-fit").unwrap();
    assert!(fit.starts_with("Expect a conflict in a.txt."), "{fit}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.operation(cx), Some(OperationKind::Patch));
    let banner = fixture.label(cx, "operation-text").unwrap();
    assert!(
        banner.starts_with("Patch in progress, commit 1 of 2"),
        "{banner}"
    );
    // The same as what is here: git has nothing to commit.
    git(&repo, &["checkout", "-q", "--ours", "a.txt"]);
    git(&repo, &["add", "a.txt"]);
    cx.update(|cx| fixture.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    assert_eq!(fixture.label(cx, "operation-continue"), None);
    fixture.click(cx, "operation-skip");
    assert_eq!(fixture.log(), "Add a file\nCinq\nFirst");
    assert_eq!(fixture.operation(cx), None);
    fixture.act(cx, Box::new(UndoLast));
    assert_eq!(fixture.log(), "Cinq\nFirst");
}

#[gpui_kit::test]
fn what_is_not_a_patch_or_does_not_fit_says_so(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    fixture.show(cx, "notes.txt");
    assert!(
        fixture
            .label(cx, "patch-note")
            .unwrap()
            .starts_with("notes.txt: ")
    );
    fixture.click(cx, "prompt-cancel");
    std::fs::write(fixture.repo().join("a.txt"), "mine\n").unwrap();
    fixture.show(cx, "two.patch");
    let fit = fixture.label(cx, "patch-fit").unwrap();
    assert!(fit.ends_with("first: a.txt."), "{fit}");
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.log(), "First", "nothing is applied");
}
