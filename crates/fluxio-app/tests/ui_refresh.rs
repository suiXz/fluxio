mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use futures::channel::mpsc;
use gpui_kit::{Entity, TestAppContext};

fn selected_summary(cx: &mut TestAppContext, view: &Entity<RepoView>) -> String {
    cx.update(|cx| {
        let v = view.read(cx);
        v.snapshot().unwrap().commits[v.selected_row().unwrap()]
            .summary
            .clone()
    })
}

fn feed(
    cx: &mut TestAppContext,
    view: &Entity<RepoView>,
) -> mpsc::UnboundedSender<fluxio_git::RepoChange> {
    let (tx, rx) = mpsc::unbounded();
    cx.update(|cx| view.update(cx, |view, cx| view.watch_changes(rx, None, cx)));
    tx
}

#[gpui_kit::test]
fn refresh_keeps_the_selected_commit(cx: &mut TestAppContext) {
    let (_dir, demo, _handle, view) = open_demo(cx);
    let tx = feed(cx, &view);
    let row = cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .position(|c| c.summary == "Fix date format")
            .unwrap()
    });
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "New work"]);
    tx.unbounded_send(fluxio_git::RepoChange::History).unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).snapshot().unwrap().commits.len(), 25));
    assert_eq!(selected_summary(cx, &view), "Fix date format");
}

#[gpui_kit::test]
fn refresh_falls_back_to_head_when_the_commit_is_gone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "first"],
    );
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "second"],
    );
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (_handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    let tx = feed(cx, &view);
    assert_eq!(selected_summary(cx, &view), "second");
    git(
        dir.path(),
        &["commit", "-q", "--amend", "--allow-empty", "-m", "Amended"],
    );
    tx.unbounded_send(fluxio_git::RepoChange::History).unwrap();
    cx.run_until_parked();
    assert_eq!(selected_summary(cx, &view), "Amended");
}

/// Reads the real repository until `failing` is set.
struct FlakyReader {
    inner: fluxio_git::GixRepository,
    failing: std::sync::atomic::AtomicBool,
    /// Clock that `get_ready` moves by one second.
    clock: Option<gpui_kit::BackgroundExecutor>,
}

impl FlakyReader {
    fn check(&self) -> Result<(), fluxio_core::ReadError> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(fluxio_core::ReadError::Backend("index locked".into()));
        }
        Ok(())
    }
}

impl fluxio_core::RepositoryReader for FlakyReader {
    fn head(&self) -> Result<fluxio_core::Head, fluxio_core::ReadError> {
        self.check()?;
        self.inner.head()
    }
    fn refs(&self) -> Result<Vec<fluxio_core::GitRef>, fluxio_core::ReadError> {
        self.check()?;
        self.inner.refs()
    }
    fn tracking(&self) -> Result<Vec<fluxio_core::Tracking>, fluxio_core::ReadError> {
        self.inner.tracking()
    }
    fn conflict(&self, path: &str) -> Result<fluxio_core::ConflictFile, fluxio_core::ReadError> {
        self.inner.conflict(path)
    }
    fn operation(&self) -> Result<Option<fluxio_core::Operation>, fluxio_core::ReadError> {
        self.inner.operation()
    }
    fn history(&self) -> Result<fluxio_core::History, fluxio_core::ReadError> {
        self.check()?;
        self.inner.history()
    }
    fn texts(&self) -> Arc<dyn fluxio_core::CommitTexts> {
        self.inner.texts()
    }
    fn commit_details(
        &self,
        id: &fluxio_core::CommitId,
    ) -> Result<fluxio_core::CommitDetails, fluxio_core::ReadError> {
        self.inner.commit_details(id)
    }
    fn file_diff(
        &self,
        id: &fluxio_core::CommitId,
        path: &str,
    ) -> Result<fluxio_core::FileDiff, fluxio_core::ReadError> {
        self.inner.file_diff(id, path)
    }
    fn compare(
        &self,
        base: &fluxio_core::CommitId,
        target: &fluxio_core::CommitId,
    ) -> Result<Vec<fluxio_core::FileChange>, fluxio_core::ReadError> {
        self.inner.compare(base, target)
    }
    fn compare_file_diff(
        &self,
        base: &fluxio_core::CommitId,
        target: &fluxio_core::CommitId,
        path: &str,
    ) -> Result<fluxio_core::FileDiff, fluxio_core::ReadError> {
        self.inner.compare_file_diff(base, target, path)
    }
    fn file_history(
        &self,
        from: &fluxio_core::CommitId,
        path: &str,
    ) -> Result<Vec<fluxio_core::FileRevision>, fluxio_core::ReadError> {
        self.inner.file_history(from, path)
    }
    fn blame(
        &self,
        id: &fluxio_core::CommitId,
        path: &str,
    ) -> Result<fluxio_core::FileBlame, fluxio_core::ReadError> {
        self.inner.blame(id, path)
    }
    fn rebase_plan(
        &self,
        base: &fluxio_core::CommitId,
    ) -> Result<fluxio_core::RebasePlan, fluxio_core::ReadError> {
        self.check()?;
        self.inner.rebase_plan(base)
    }
    fn get_ready(&self) {
        if let Some(clock) = &self.clock {
            clock.advance_clock(std::time::Duration::from_secs(1));
        }
    }
    fn working_changes(&self) -> Result<fluxio_core::WorkingChanges, fluxio_core::ReadError> {
        self.check()?;
        self.inner.working_changes()
    }
    fn without_lines(
        &self,
        path: &str,
        selected: &[fluxio_core::DiffLine],
    ) -> Result<Option<fluxio_core::WithoutLines>, fluxio_core::ReadError> {
        self.inner.without_lines(path, selected)
    }
    fn partial_patch(
        &self,
        area: fluxio_core::ChangeArea,
        path: &str,
        selected: &[fluxio_core::DiffLine],
    ) -> Result<Option<Vec<u8>>, fluxio_core::ReadError> {
        self.inner.partial_patch(area, path, selected)
    }
    fn working_file_diff(
        &self,
        area: fluxio_core::ChangeArea,
        path: &str,
    ) -> Result<fluxio_core::FileDiff, fluxio_core::ReadError> {
        self.inner.working_file_diff(area, path)
    }
}

#[gpui_kit::test]
fn failed_refresh_keeps_the_history_and_shows_a_banner(cx: &mut TestAppContext) {
    use gpui_kit::AppContext;
    use gpui_kit::test::TestWindowExt;
    use std::sync::atomic::Ordering;

    let dir = tempfile::tempdir().unwrap();
    let demo = common::make_demo(dir.path());
    let reader = Arc::new(FlakyReader {
        inner: fluxio_git::GixRepository::open(&demo).unwrap(),
        failing: false.into(),
        clock: None,
    });
    let (handle, view) = open_repo(cx, reader.clone(), &demo, &dir.path().join("settings"));
    let tx = feed(cx, &view);

    reader.failing.store(true, Ordering::SeqCst);
    tx.unbounded_send(fluxio_git::RepoChange::History).unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).snapshot().unwrap().commits.len(), 24));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("commit-list").visible());
        let banner = window.find("refresh-error");
        assert!(banner.label().unwrap().contains("index locked"));
    })
    .unwrap();

    reader.failing.store(false, Ordering::SeqCst);
    tx.unbounded_send(fluxio_git::RepoChange::History).unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("refresh-error").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn getting_ready_does_not_delay_the_next_reading(cx: &mut TestAppContext) {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let demo = common::make_demo(dir.path());
    let reader = Arc::new(FlakyReader {
        inner: fluxio_git::GixRepository::open(&demo).unwrap(),
        failing: false.into(),
        clock: Some(cx.executor()),
    });
    let (_handle, view) = open_repo(cx, reader, &demo, &dir.path().join("settings"));
    std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
    // Less than the rest that a reading of one second would ask for.
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    cx.update(|cx| assert!(view.read(cx).snapshot().unwrap().has_working()));
}
