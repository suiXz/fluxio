mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::LoadState;
use fluxio_core::{CommitDetails, CommitId, FileDiff, GitRef, Head, ReadError, RepositoryReader};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

#[gpui_kit::test]
fn shows_every_commit_and_selects_head(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(matches!(v.load_state(), LoadState::Ready));
        assert_eq!(v.snapshot().unwrap().commits.len(), 24);
        assert_eq!(v.selected_row(), Some(2));
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(("commit-row", 2usize)).label(),
            Some("Local work not pushed")
        );
        assert_eq!(
            window.find(("commit-row", 0usize)).label(),
            Some("WIP readme tweak")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn click_and_keys_move_the_selection(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("commit-row", 5usize), cx);
    })
    .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(5)));
    cx.update_window(handle, |_, window, cx| window.press("down", cx))
        .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(6)));
    cx.update_window(handle, |_, window, cx| window.press("k", cx))
        .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(5)));
}

#[gpui_kit::test]
fn only_visible_rows_are_rendered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for i in 0..60 {
        git(
            dir.path(),
            &["commit", "-q", "--allow-empty", "-m", &format!("c{i}")],
        );
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    cx.update(|cx| assert_eq!(view.read(cx).snapshot().unwrap().commits.len(), 60));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("commit-row", 1usize)).is_some());
        assert!(window.try_find(("commit-row", 59usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn empty_repository_shows_an_empty_state(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (handle, _view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("empty-repo").visible());
    })
    .unwrap();
}

struct FailingReader;

fn failure() -> ReadError {
    ReadError::Backend("disk unreadable".into())
}

impl RepositoryReader for FailingReader {
    fn head(&self) -> Result<Head, ReadError> {
        Err(failure())
    }
    fn refs(&self) -> Result<Vec<GitRef>, ReadError> {
        Err(failure())
    }
    fn tracking(&self) -> Result<Vec<fluxio_core::Tracking>, ReadError> {
        Err(failure())
    }
    fn conflict(&self, _path: &str) -> Result<fluxio_core::ConflictFile, fluxio_core::ReadError> {
        Err(failure())
    }
    fn operation(&self) -> Result<Option<fluxio_core::Operation>, ReadError> {
        Err(failure())
    }
    fn history(&self) -> Result<fluxio_core::History, ReadError> {
        Err(failure())
    }
    fn texts(&self) -> Arc<dyn fluxio_core::CommitTexts> {
        unreachable!("the history is never read")
    }
    fn commit_details(&self, _: &CommitId) -> Result<CommitDetails, ReadError> {
        Err(failure())
    }
    fn file_diff(&self, _: &CommitId, _: &str) -> Result<FileDiff, ReadError> {
        Err(failure())
    }
    fn compare(
        &self,
        _: &CommitId,
        _: &CommitId,
    ) -> Result<Vec<fluxio_core::FileChange>, ReadError> {
        Err(failure())
    }
    fn compare_file_diff(
        &self,
        _: &CommitId,
        _: &CommitId,
        _: &str,
    ) -> Result<FileDiff, ReadError> {
        Err(failure())
    }
    fn file_history(
        &self,
        _: &CommitId,
        _: &str,
    ) -> Result<Vec<fluxio_core::FileRevision>, ReadError> {
        Err(failure())
    }
    fn blame(&self, _: &CommitId, _: &str) -> Result<fluxio_core::FileBlame, ReadError> {
        Err(failure())
    }
    fn rebase_plan(&self, _: &CommitId) -> Result<fluxio_core::RebasePlan, ReadError> {
        Err(failure())
    }
    fn working_changes(&self) -> Result<fluxio_core::WorkingChanges, ReadError> {
        Err(failure())
    }
    fn without_lines(
        &self,
        _: &str,
        _: &[fluxio_core::DiffLine],
    ) -> Result<Option<fluxio_core::WithoutLines>, fluxio_core::ReadError> {
        Err(failure())
    }
    fn partial_patch(
        &self,
        _: fluxio_core::ChangeArea,
        _: &str,
        _: &[fluxio_core::DiffLine],
    ) -> Result<Option<Vec<u8>>, fluxio_core::ReadError> {
        Err(failure())
    }
    fn working_file_diff(
        &self,
        _: fluxio_core::ChangeArea,
        _: &str,
    ) -> Result<FileDiff, ReadError> {
        Err(failure())
    }
}

#[gpui_kit::test]
fn unreadable_repository_shows_the_error(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, view) = open_repo(
        cx,
        Arc::new(FailingReader),
        dir.path(),
        &dir.path().join("settings"),
    );
    cx.update(|cx| assert!(matches!(view.read(cx).load_state(), LoadState::Failed(_))));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("load-error").visible());
    })
    .unwrap();
}
