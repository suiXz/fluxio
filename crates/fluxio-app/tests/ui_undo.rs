mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::settings::Draft;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// The demo with an author, after `prepare`, on its uncommitted changes.
fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    for (key, value) in [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "false"),
    ] {
        git(&demo, &["config", key, value]);
    }
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture.update(cx, |view, cx| view.select_working(cx));
    fixture.reload(cx);
    fixture
}

impl Fixture {
    fn update(
        &self,
        cx: &mut TestAppContext,
        update: impl FnOnce(&mut RepoView, &mut gpui_kit::Context<RepoView>),
    ) {
        cx.update(|cx| self.view.update(cx, update));
        cx.run_until_parked();
    }

    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        self.update(cx, |view, cx| view.reload(cx));
        self.label(cx, "toolbar");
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
        self.reload(cx);
    }

    fn type_title(&self, cx: &mut TestAppContext, text: &str) {
        self.click(cx, "commit-title");
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn commit(&self, cx: &mut TestAppContext, title: &str) {
        self.type_title(cx, title);
        self.click(cx, "commit-button");
    }

    fn undo(&self, cx: &mut TestAppContext) {
        self.update(cx, |view, cx| view.undo_last(cx));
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

    /// Title of the newest message.
    fn said(&self, cx: &mut TestAppContext) -> Option<String> {
        (0..20usize)
            .rev()
            .find_map(|id| self.label(cx, ("notification-title", id)))
    }

    fn draft(&self, cx: &mut TestAppContext) -> Draft {
        self.label(cx, "toolbar");
        cx.update(|cx| self.view.read(cx).commit_draft(cx))
    }

    fn at(&self, rev: &str) -> String {
        git(&self.demo, &["rev-parse", rev])
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.demo, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }
}

fn staged_change(demo: &Path) {
    git(demo, &["stash", "-q", "--include-untracked"]);
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    git(demo, &["add", "README.md"]);
}

#[gpui_kit::test]
fn a_commit_is_undone_with_its_files_and_its_message(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    let before = fixture.at("HEAD");
    fixture.commit(cx, "Change the README");
    assert_ne!(fixture.at("HEAD"), before);
    assert_eq!(fixture.draft(cx), Draft::default());
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(fixture.draft(cx).title, "Change the README");
    assert_eq!(fixture.said(cx).as_deref(), Some("Commit undone"));
}

#[gpui_kit::test]
fn undoing_a_commit_keeps_what_was_typed_since(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    });
    fixture.commit(cx, "Change the README");
    fixture.type_title(cx, "Next work");
    fixture.undo(cx);
    assert_eq!(fixture.status(), ["M  README.md", "?? new.txt"]);
    assert_eq!(fixture.draft(cx).title, "Next work");
}

#[gpui_kit::test]
fn an_amend_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        git(demo, &["commit", "-q", "-m", "Mine"]);
        std::fs::write(demo.join("README.md"), "changed again\n").unwrap();
        git(demo, &["add", "README.md"]);
    });
    let before = fixture.at("HEAD");
    fixture.click(cx, "commit-amend");
    fixture.click(cx, "commit-button");
    assert_ne!(fixture.at("HEAD"), before);
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), before);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(fixture.said(cx).as_deref(), Some("Amend undone"));
}

#[gpui_kit::test]
fn a_commit_already_pushed_is_not_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    fixture.commit(cx, "Change the README");
    let made = fixture.at("HEAD");
    git(
        &fixture.demo,
        &["update-ref", "refs/remotes/origin/main", &made],
    );
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to undo"));
}

#[gpui_kit::test]
fn a_commit_made_elsewhere_since_is_never_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx, staged_change);
    fixture.type_title(cx, "Change the README");
    // Made in a terminal, and not seen here yet.
    let elsewhere = ["commit", "-q", "--allow-empty", "--only", "-m", "Else"];
    git(&fixture.demo, &elsewhere);
    fixture.click(cx, "commit-button");
    let made = fixture.at("HEAD");
    assert_eq!(
        git(&fixture.demo, &["log", "-1", "--format=%s", "HEAD~1"]),
        "Else"
    );
    fixture.undo(cx);
    assert_eq!(fixture.at("main"), made);
}

#[gpui_kit::test]
fn the_first_commit_of_a_repository_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["switch", "-q", "--orphan", "fresh"]);
        std::fs::write(demo.join("one.txt"), "one\n").unwrap();
        git(demo, &["add", "one.txt"]);
    });
    fixture.commit(cx, "Start");
    assert_eq!(git(&fixture.demo, &["log", "--format=%s"]), "Start");
    fixture.undo(cx);
    let head = git(&fixture.demo, &["for-each-ref", "refs/heads/fresh"]);
    assert_eq!(head, "");
    assert!(fixture.status().contains(&"A  one.txt".to_owned()));
}

#[gpui_kit::test]
fn only_the_last_action_is_undone(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        staged_change(demo);
        git(demo, &["tag", "v9"]);
    });
    let object = fluxio_core::CommitId::new(fixture.at("v9"));
    fixture.update(cx, |view, cx| {
        let name = "v9".to_owned();
        view.run_action(
            fluxio_git::actions::GitAction::DeleteTag { name, object },
            cx,
        )
    });
    fixture.reload(cx);
    fixture.commit(cx, "Change the README");
    fixture.undo(cx);
    assert_eq!(fixture.status(), ["M  README.md"]);
    assert_eq!(git(&fixture.demo, &["tag", "--list", "v9"]), "");
    fixture.undo(cx);
    assert_eq!(fixture.said(cx).as_deref(), Some("Nothing to undo"));
}
