//! Giving files to Git LFS from their menu, and the list of what it keeps.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, open_repo};
use fluxio_app::git_choice::{GitSearch, search_again};
use fluxio_app::ui::commands::RepoCommand;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use fluxio_git::programs::{GitLfs, GitPrograms};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Unstaged files: "a.txt" changed, "art/one.psd" and "art/two.psd" new.
fn open(cx: &mut TestAppContext, lfs: Option<GitLfs>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("art")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    std::fs::write(repo.join("a.txt"), "first\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "add"]);
    std::fs::write(repo.join("a.txt"), "second\n").unwrap();
    for name in ["one.psd", "two.psd"] {
        std::fs::write(repo.join("art").join(name), "x\n").unwrap();
    }
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: Arc::new(move |_| GitPrograms {
                lfs: lfs.clone(),
                ..Default::default()
            }),
            check: Arc::new(|_| None),
        });
        search_again(cx);
    });
    cx.run_until_parked();
    let fixture = Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    };
    fixture.click(cx, "working-row");
    fixture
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

    fn right_click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click_entry(&self, cx: &mut TestAppContext, entry: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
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

    fn attributes(&self) -> Option<String> {
        std::fs::read_to_string(self.repo.join(".gitattributes")).ok()
    }

    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

const LINE: &str = " filter=lfs diff=lfs merge=lfs -text\n";

fn bundled() -> Option<GitLfs> {
    Some(GitLfs {
        version: "3.8.1".into(),
        is_bundled: true,
    })
}

#[gpui_kit::test]
fn a_kind_of_file_is_tracked_then_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx, bundled());
    fixture.right_click(cx, ("unstaged-file", 1usize));
    fixture.click_entry(cx, "Track with Git LFS…");
    let kind = fixture.label(cx, ("lfs-scope", 0usize));
    assert_eq!(kind.as_deref(), Some("All .psd files, *.psd"));
    assert!(fixture.label(cx, "lfs-warning").is_some());
    fixture.key(cx, "enter");
    assert_eq!(fixture.attributes(), Some(format!("*.psd{LINE}")));
    let text = fixture.label(cx, ("notification-text", 0usize));
    assert_eq!(text.as_deref(), Some("*.psd is added to .gitattributes."));
    fixture.click(cx, ("notification-rule-back", 0usize));
    assert_eq!(fixture.attributes(), None);
}

#[gpui_kit::test]
fn the_folder_or_the_file_alone_can_be_tracked(cx: &mut TestAppContext) {
    for (scope, pattern) in [(1usize, "art/**"), (2, "art/one.psd")] {
        let fixture = open(cx, bundled());
        fixture.right_click(cx, ("unstaged-file", 1usize));
        fixture.click_entry(cx, "Track with Git LFS…");
        fixture.click(cx, ("lfs-scope", scope));
        fixture.click(cx, "prompt-confirm");
        assert_eq!(fixture.attributes(), Some(format!("{pattern}{LINE}")));
    }
}

#[gpui_kit::test]
fn nothing_is_tracked_without_git_lfs(cx: &mut TestAppContext) {
    let fixture = open(cx, None);
    fixture.right_click(cx, ("unstaged-file", 1usize));
    fixture.click_entry(cx, "Track with Git LFS…");
    let why = fixture.label(cx, "lfs-warning");
    let expected = "Git LFS is not installed on this computer.";
    assert_eq!(why.as_deref(), Some(expected));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.attributes(), None);
}

#[gpui_kit::test]
fn the_patterns_are_listed_added_and_removed(cx: &mut TestAppContext) {
    let fixture = open(cx, bundled());
    let ask = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            let ask = RepoCommand::LargeFiles;
            fixture
                .view
                .update(cx, |view, cx| view.run_command(&ask, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    ask(cx);
    let text = fixture.label(cx, "prompt-text").unwrap();
    assert!(text.starts_with("No file is tracked."), "{text}");
    fixture.click(cx, "lfs-add");
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("*.txt", cx);
    })
    .unwrap();
    fixture.key(cx, "enter");
    assert_eq!(fixture.attributes(), Some(format!("*.txt{LINE}")));
    let row = fixture.label(cx, ("lfs-tracked", 0usize));
    assert_eq!(row.as_deref(), Some("*.txt, 1 file, 0.0 KiB"));
    fixture.click(cx, ("lfs-stop", 0usize));
    assert_eq!(fixture.attributes().as_deref(), Some(""));
    assert_eq!(fixture.label(cx, ("lfs-tracked", 0usize)), None);
}
