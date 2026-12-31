mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use common::{git, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::{
    CommitDetails, CommitId, FileBlame, FileChange, FileDiff, FileRevision, GitRef, Head,
    ReadError, RepositoryReader,
};
use fluxio_git::GixRepository;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, BackgroundExecutor, Entity, TestAppContext};

/// Reads a real repository and counts what is asked for.
struct CountingReader {
    inner: GixRepository,
    /// Commits whose details were read.
    details: AtomicUsize,
    /// Readings of the changed files; each takes one second of `clock` once `slow` is set.
    files: AtomicUsize,
    slow: AtomicBool,
    clock: BackgroundExecutor,
}

impl RepositoryReader for CountingReader {
    fn head(&self) -> Result<Head, ReadError> {
        self.inner.head()
    }
    fn refs(&self) -> Result<Vec<GitRef>, ReadError> {
        self.inner.refs()
    }
    fn tags(&self) -> Result<Vec<fluxio_core::TagInfo>, ReadError> {
        self.inner.tags()
    }
    fn tracking(&self) -> Result<Vec<fluxio_core::Tracking>, ReadError> {
        self.inner.tracking()
    }
    fn conflict(&self, path: &str) -> Result<fluxio_core::ConflictFile, fluxio_core::ReadError> {
        self.inner.conflict(path)
    }
    fn operation(&self) -> Result<Option<fluxio_core::Operation>, ReadError> {
        self.inner.operation()
    }
    fn history(&self) -> Result<fluxio_core::History, ReadError> {
        self.inner.history()
    }
    fn texts(&self) -> std::sync::Arc<dyn fluxio_core::CommitTexts> {
        self.inner.texts()
    }
    fn commit_details(&self, id: &CommitId) -> Result<CommitDetails, ReadError> {
        self.details.fetch_add(1, Ordering::SeqCst);
        self.inner.commit_details(id)
    }
    fn file_diff(&self, id: &CommitId, path: &str) -> Result<FileDiff, ReadError> {
        self.inner.file_diff(id, path)
    }
    fn compare(&self, base: &CommitId, target: &CommitId) -> Result<Vec<FileChange>, ReadError> {
        self.inner.compare(base, target)
    }
    fn compare_file_diff(
        &self,
        base: &CommitId,
        target: &CommitId,
        path: &str,
    ) -> Result<FileDiff, ReadError> {
        self.inner.compare_file_diff(base, target, path)
    }
    fn file_history(&self, from: &CommitId, path: &str) -> Result<Vec<FileRevision>, ReadError> {
        self.inner.file_history(from, path)
    }
    fn blame(&self, id: &CommitId, path: &str) -> Result<FileBlame, ReadError> {
        self.inner.blame(id, path)
    }
    fn rebase_plan(&self, base: &CommitId) -> Result<fluxio_core::RebasePlan, ReadError> {
        self.inner.rebase_plan(base)
    }
    fn working_changes(&self) -> Result<fluxio_core::WorkingChanges, ReadError> {
        self.files.fetch_add(1, Ordering::SeqCst);
        if self.slow.load(Ordering::SeqCst) {
            self.clock.advance_clock(Duration::from_secs(1));
        }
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
    ) -> Result<FileDiff, ReadError> {
        self.inner.working_file_diff(area, path)
    }
}

/// Commits c29 (newest) to c0, with c29 selected and its details read.
fn open_counted(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Arc<CountingReader>,
    AnyWindowHandle,
    Entity<RepoView>,
) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for i in 0..30 {
        let message = format!("c{i}");
        git(
            dir.path(),
            &["commit", "-q", "--allow-empty", "-m", &message],
        );
    }
    let reader = Arc::new(CountingReader {
        inner: GixRepository::open(dir.path()).unwrap(),
        details: AtomicUsize::new(0),
        files: AtomicUsize::new(0),
        slow: AtomicBool::new(false),
        clock: cx.executor(),
    });
    let settings = dir.path().join("settings");
    let (handle, view) = open_repo(cx, reader.clone(), dir.path(), &settings);
    assert_eq!(reader.details.load(Ordering::SeqCst), 1);
    (dir, reader, handle, view)
}

/// Presses `key` as a held key does: again and again, without a pause.
fn hold(cx: &mut TestAppContext, handle: AnyWindowHandle, key: &str, times: usize) {
    for _ in 0..times {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(30));
    }
}

fn wait(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
}

fn shown(cx: &mut TestAppContext, view: &Entity<RepoView>) -> Option<String> {
    cx.update(|cx| {
        let view = view.read(cx);
        Some(view.detail()?.commit.summary.clone())
    })
}

#[gpui_kit::test]
fn holding_an_arrow_reads_only_the_first_and_the_last_commit(cx: &mut TestAppContext) {
    let (_dir, reader, handle, view) = open_counted(cx);
    hold(cx, handle, "down", 20);
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(20)));
    assert_eq!(reader.details.load(Ordering::SeqCst), 2);
    wait(cx);
    assert_eq!(reader.details.load(Ordering::SeqCst), 3);
    assert_eq!(shown(cx, &view).as_deref(), Some("c9"));
}

#[gpui_kit::test]
fn a_single_press_shows_the_details_at_once(cx: &mut TestAppContext) {
    let (_dir, reader, handle, view) = open_counted(cx);
    for (expected, reads) in [("c28", 2), ("c27", 3)] {
        hold(cx, handle, "down", 1);
        assert_eq!(shown(cx, &view).as_deref(), Some(expected));
        wait(cx);
        assert_eq!(reader.details.load(Ordering::SeqCst), reads);
    }
}

#[gpui_kit::test]
fn a_click_shows_the_details_at_once_even_after_the_arrows(cx: &mut TestAppContext) {
    let (_dir, reader, handle, view) = open_counted(cx);
    hold(cx, handle, "down", 5);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("commit-row", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(shown(cx, &view).as_deref(), Some("c27"));
    wait(cx);
    assert_eq!(reader.details.load(Ordering::SeqCst), 3);
}

#[gpui_kit::test]
fn going_fast_through_search_results_reads_only_the_first_and_the_last(cx: &mut TestAppContext) {
    let (_dir, reader, handle, view) = open_counted(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("secondary-f", cx);
        window.render_frame(cx);
        window.input("c", cx);
    })
    .unwrap();
    wait(cx);
    let before = reader.details.load(Ordering::SeqCst);
    hold(cx, handle, "down", 10);
    wait(cx);
    assert_eq!(reader.details.load(Ordering::SeqCst), before + 2);
    assert_eq!(shown(cx, &view).as_deref(), Some("c19"));
}

#[gpui_kit::test]
fn the_files_rest_ten_times_as_long_as_their_reading(cx: &mut TestAppContext) {
    let (_dir, reader, handle, view) = open_counted(cx);
    let changed = |cx: &mut TestAppContext| {
        cx.update(|cx| view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        reader.files.load(Ordering::SeqCst)
    };
    reader.slow.store(true, Ordering::SeqCst);
    let first = changed(cx);
    cx.executor().advance_clock(Duration::from_secs(9));
    assert_eq!(changed(cx), first, "still resting");
    cx.executor().advance_clock(Duration::from_secs(1));
    assert_eq!(changed(cx), first + 1);
}
