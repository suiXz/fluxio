mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::{choose_in_menu, git, open_demo, with_git};
use fluxio_app::open_with::OpenWith;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// `main` and `origin/main` both change the README since they parted.
fn conflicting(demo: &Path) {
    git(
        demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(demo, &["config", "user.name", "Test"]);
    git(demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    std::fs::write(other.join("README.md"), "theirs\n").unwrap();
    git(&other, &["commit", "-q", "-am", "Theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    git(demo, &["commit", "-q", "-am", "Mine"]);
}

fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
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
        // The files read after git are drawn at the next frame.
        self.label(cx, "toolbar");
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

    fn banner(&self, cx: &mut TestAppContext) -> Option<String> {
        self.label(cx, "operation-text")
    }

    fn said(&self, cx: &mut TestAppContext, id: usize) -> (String, String) {
        let title = self.label(cx, ("notification-title", id));
        let text = self.label(cx, ("notification-text", id));
        (title.unwrap_or_default(), text.unwrap_or_default())
    }

    fn last(&self) -> String {
        git(&self.demo, &["log", "-1", "--format=%s"])
    }

    fn resolve_readme(&self, cx: &mut TestAppContext) {
        std::fs::write(self.demo.join("README.md"), "both\n").unwrap();
        let mark = self.label(cx, ("stage-file", 0usize));
        assert_eq!(mark.as_deref(), Some("Mark README.md as resolved"));
        self.click(cx, ("stage-file", 0usize));
    }
}

fn pair(title: &str, text: &str) -> (String, String) {
    (title.into(), text.into())
}

#[gpui_kit::test]
fn a_conflicting_pull_waits_for_the_files_to_be_resolved(cx: &mut TestAppContext) {
    let fixture = open(cx, conflicting);
    assert_eq!(fixture.label(cx, "operation"), None);
    fixture.click(cx, "pull");
    let banner = fixture.banner(cx);
    assert_eq!(
        banner.as_deref(),
        Some("Merge in progress: 1 file in conflict")
    );
    // The banner says it all: no message over the graph.
    assert_eq!(fixture.said(cx, 0), pair("", ""));
    // Off while a conflict is left.
    fixture.click(cx, "operation-continue");
    assert!(fixture.banner(cx).is_some());

    fixture.resolve_readme(cx);
    let banner = fixture.banner(cx);
    let text = "Merge in progress: conflicts resolved, ready to continue";
    assert_eq!(banner.as_deref(), Some(text));
    fixture.click(cx, "operation-continue");
    assert_eq!(fixture.label(cx, "operation"), None);
    assert_eq!(fixture.said(cx, 0), pair("Merge done", ""));
    let parents = git(&fixture.demo, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split(' ').count(), 2);
}

#[gpui_kit::test]
fn an_abort_puts_everything_back(cx: &mut TestAppContext) {
    let fixture = open(cx, conflicting);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    fixture.reload(cx);
    let banner = fixture.banner(cx);
    // The demo's own commit comes first, without conflict.
    let text = "Rebase in progress, commit 2 of 2: 1 file in conflict";
    assert_eq!(banner.as_deref(), Some(text));
    fixture.click(cx, "operation-abort");
    assert_eq!(fixture.label(cx, "operation"), None);
    assert_eq!(fixture.said(cx, 0), pair("Rebase aborted", ""));
    assert_eq!(fixture.last(), "Mine");
}

#[gpui_kit::test]
fn a_rebase_can_skip_the_commit_in_conflict(cx: &mut TestAppContext) {
    let fixture = open(cx, conflicting);
    choose_in_menu(cx, fixture.handle, "pull-menu", "Pull (rebase)");
    fixture.reload(cx);
    fixture.click(cx, "operation-skip");
    assert_eq!(fixture.label(cx, "operation"), None);
    assert_eq!(fixture.said(cx, 0), pair("Commit skipped", ""));
    let log = git(&fixture.demo, &["log", "-2", "--format=%s"]);
    assert_eq!(log, "Local work not pushed\nTheirs");
}

#[gpui_kit::test]
fn a_merge_there_was_already_shows_the_banner(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        conflicting(demo);
        git(demo, &["fetch", "-q"]);
        // Started in a terminal: git stops on the conflict.
        let merge = std::process::Command::new("git")
            .current_dir(demo)
            .args(["merge", "-q", "origin/main"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(!merge.status.success());
    });
    // The files read at the opening rest a while before they are read again.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    fixture.reload(cx);
    let banner = fixture.banner(cx);
    assert_eq!(
        banner.as_deref(),
        Some("Merge in progress: 1 file in conflict")
    );
    assert_eq!(fixture.label(cx, "operation-skip"), None);
}

#[gpui_kit::test]
fn the_files_in_conflict_open_in_the_editor(cx: &mut TestAppContext) {
    let fixture = open(cx, conflicting);
    let folder = fixture._dir.path().join("Applications");
    std::fs::create_dir_all(folder.join("Zed.app")).unwrap();
    let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let record = opened.clone();
    cx.update(|cx| {
        cx.set_global(OpenWith {
            folders: vec![folder],
            open: Rc::new(move |_, target, _| record.borrow_mut().push(target.to_path_buf())),
        })
    });
    fixture.click(cx, "pull");
    let open = fixture.label(cx, "operation-open");
    assert_eq!(open.as_deref(), Some("Open in Zed"));
    fixture.click(cx, "operation-open");
    let opened: Vec<PathBuf> = opened
        .borrow()
        .iter()
        .map(|p| fluxio_testkit::real_path(p))
        .collect();
    assert_eq!(
        opened,
        [fluxio_testkit::real_path(&fixture.demo.join("README.md"))]
    );
}

/// Runs git as a terminal would; it stops on the conflict.
fn stopped(demo: &Path, args: &[&str]) {
    let run = std::process::Command::new("git")
        .current_dir(demo)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(!run.status.success());
}

/// `side` changes the README like `main` does, then adds a file.
fn side_branch(demo: &Path, readme: &str) -> String {
    git(demo, &["config", "user.name", "Test"]);
    git(demo, &["config", "user.email", "test@example.test"]);
    git(demo, &["stash", "-q", "--include-untracked"]);
    git(demo, &["switch", "-q", "-c", "side"]);
    std::fs::write(demo.join("README.md"), readme).unwrap();
    git(demo, &["commit", "-q", "-am", "Side readme"]);
    git(demo, &["switch", "-q", "main"]);
    std::fs::write(demo.join("README.md"), "main\n").unwrap();
    git(demo, &["commit", "-q", "-am", "Main readme"]);
    git(demo, &["rev-parse", "side"])
}

#[gpui_kit::test]
fn the_banner_names_the_commit_being_picked(cx: &mut TestAppContext) {
    let sha = Rc::new(RefCell::new(String::new()));
    let picked = sha.clone();
    let fixture = open(cx, move |demo| {
        let id = side_branch(demo, "side\n");
        stopped(demo, &["cherry-pick", &id]);
        *picked.borrow_mut() = id;
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    fixture.reload(cx);
    let short = sha.borrow()[..7].to_owned();
    let banner = fixture.banner(cx);
    let expected = format!("Cherry-pick of {short} in progress: 1 file in conflict");
    assert_eq!(banner.as_deref(), Some(expected.as_str()));
    assert!(fixture.label(cx, "operation-skip").is_some());
    fixture.click(cx, "operation-abort");
    assert_eq!(fixture.banner(cx), None);
    assert_eq!(fixture.last(), "Main readme");
}

#[gpui_kit::test]
fn an_empty_cherry_pick_offers_to_keep_or_skip_it(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        let id = side_branch(demo, "main\n");
        stopped(demo, &["cherry-pick", &id]);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    fixture.reload(cx);
    let banner = fixture.banner(cx).unwrap_or_default();
    assert!(
        banner.ends_with(": the commit has become empty"),
        "{banner}"
    );
    assert_eq!(fixture.label(cx, "operation-continue"), None);
    fixture.click(cx, "operation-keep-empty");
    assert_eq!(fixture.banner(cx), None);
    assert_eq!(fixture.last(), "Side readme");
}

#[gpui_kit::test]
fn a_revert_in_conflict_shows_the_banner(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        side_branch(demo, "side\n");
        git(demo, &["switch", "-q", "side"]);
        std::fs::write(demo.join("README.md"), "later\n").unwrap();
        git(demo, &["commit", "-q", "-am", "Later readme"]);
        let reverted = git(demo, &["rev-parse", "HEAD~1"]);
        stopped(demo, &["revert", "--no-edit", &reverted]);
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    fixture.reload(cx);
    let banner = fixture.banner(cx).unwrap_or_default();
    assert!(banner.starts_with("Revert of "), "{banner}");
    assert_eq!(fixture.label(cx, "operation-skip"), None);
}
