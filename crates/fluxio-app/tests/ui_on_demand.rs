//! Old files still on the server: they come when something shows them, and the reason is told when
//! they do not.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, leave_old_files, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Context, ElementId, Entity, TestAppContext, Window};

struct Fixture {
    _dir: tempfile::TempDir,
    server: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

const MARK: &str = "not-here:a.txt";

/// Three commits that change `a.txt`, of which only the last version is here; the second one is
/// selected.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let root = base.join("work");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    for text in ["one\n", "two\n", "three\n"] {
        std::fs::write(root.join("a.txt"), text).unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-q", "-m", text.trim()]);
    }
    let server = leave_old_files(&root);
    let reader = Arc::new(GixRepository::open(&root).unwrap());
    let (handle, view) = open_repo(cx, reader, &root, &base.join("settings"));
    cx.update(with_git);
    let fixture = Fixture {
        _dir: dir,
        server,
        handle,
        view,
    };
    fixture.act(cx, |view, _, cx| view.select_row(1, cx));
    fixture
}

impl Fixture {
    fn act(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut RepoView, &mut Window, &mut Context<RepoView>),
    ) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| act(view, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: &'static str) -> Option<String> {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(ElementId::Name(id.into()))?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn has_diff(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.view.read(cx).diff_document().is_some())
    }

    fn move_server(&self, back: bool) {
        let gone = self.server.with_file_name("gone");
        match back {
            true => std::fs::rename(&gone, &self.server).unwrap(),
            false => std::fs::rename(&self.server, &gone).unwrap(),
        }
    }
}

#[gpui_kit::test]
fn a_version_comes_when_it_is_opened_and_its_lines_are_counted(cx: &mut TestAppContext) {
    let f = open(cx);
    let note = f.label(cx, MARK);
    assert_eq!(
        note.as_deref(),
        Some("Not downloaded yet: it comes when you open it.")
    );
    f.act(cx, |view, window, cx| {
        view.open_diff("a.txt".into(), window, cx)
    });
    assert!(f.has_diff(cx));
    assert_eq!(f.label(cx, MARK), None);
}

#[gpui_kit::test]
fn without_the_server_the_reason_is_told_and_it_can_be_tried_again(cx: &mut TestAppContext) {
    let f = open(cx);
    f.move_server(false);
    f.act(cx, |view, window, cx| {
        view.open_diff("a.txt".into(), window, cx)
    });
    let said = f.label(cx, "file-waiting").unwrap();
    assert!(said.starts_with("This version is still on the server"));
    assert!(said.contains("does not appear to be a git"), "{said}");
    f.move_server(true);
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("receive-again", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(f.has_diff(cx));
}

#[gpui_kit::test]
fn blame_and_content_bring_what_they_show(cx: &mut TestAppContext) {
    let f = open(cx);
    f.act(cx, |view, window, cx| {
        view.open_file_content("a.txt", window, cx)
    });
    assert!(cx.update(|cx| f.view.read(cx).blame_is_dark().is_some()));
    f.act(cx, |view, _, cx| view.select_row(2, cx));
    f.move_server(false);
    f.act(cx, |view, window, cx| view.open_blame("a.txt", window, cx));
    assert!(cx.update(|cx| f.view.read(cx).blame_is_dark().is_none()));
    f.move_server(true);
    f.act(cx, |view, window, cx| view.open_blame("a.txt", window, cx));
    assert!(cx.update(|cx| f.view.read(cx).blame_is_dark().is_some()));
}
