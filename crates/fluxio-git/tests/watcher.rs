mod common;

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use common::{git, make_demo};
use fluxio_git::{GixRepository, RepoChange, RepositoryWatcher};

fn repo_with_one_commit() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "first"],
    );
    dir
}

fn watch(repo: &GixRepository) -> (RepositoryWatcher, mpsc::Receiver<RepoChange>) {
    let (tx, rx) = mpsc::channel();
    let watcher = RepositoryWatcher::start(repo, move |change| {
        let _ = tx.send(change);
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    (watcher, rx)
}

/// Whether the history is reported within 5 seconds, whatever comes before it.
fn history_changed(rx: &mpsc::Receiver<RepoChange>) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while let Ok(change) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if change == RepoChange::History {
            return true;
        }
    }
    false
}

#[test]
fn fires_after_a_commit() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "second"],
    );
    assert!(history_changed(&rx));
}

#[test]
fn staging_a_file_changes_the_files_not_the_history() {
    let dir = repo_with_one_commit();
    std::fs::write(dir.path().join("file.txt"), "hello\n").unwrap();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(dir.path(), &["add", "file.txt"]);
    let first = rx.recv_timeout(Duration::from_secs(5));
    assert_eq!(first, Ok(RepoChange::Files));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(rx.try_iter().all(|change| change == RepoChange::Files));
}

// Elsewhere, following every folder costs too much: the files are read when the window comes back.
#[cfg(target_os = "macos")]
#[test]
fn saving_a_file_in_a_folder_changes_the_files() {
    let dir = repo_with_one_commit();
    std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    while rx.recv_timeout(Duration::from_millis(800)).is_ok() {}
    std::fs::write(dir.path().join("src/deep/file.txt"), "hello\n").unwrap();
    let change = rx.recv_timeout(Duration::from_secs(5));
    assert_eq!(change, Ok(RepoChange::Files));
}

#[test]
fn objects_written_by_git_change_nothing() {
    let dir = repo_with_one_commit();
    std::fs::create_dir_all(dir.path().join(".git/objects/ab")).unwrap();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    while rx.recv_timeout(Duration::from_millis(800)).is_ok() {}
    std::fs::write(dir.path().join(".git/objects/ab/cdef"), "x").unwrap();
    std::fs::write(dir.path().join(".git/index.lock"), "x").unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(1500)),
        Err(RecvTimeoutError::Timeout)
    );
}

#[test]
fn fires_for_a_commit_made_from_the_main_repo_when_watching_a_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let worktree = dir.path().join("wt");
    git(
        &demo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            worktree.to_str().unwrap(),
        ],
    );
    let repo = GixRepository::open(&worktree).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "from main"]);
    assert!(history_changed(&rx));
}

#[test]
fn stops_when_dropped() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (watcher, rx) = watch(&repo);
    drop(watcher);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "second"],
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(1500)),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn fires_after_a_checkout() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(dir.path(), &["checkout", "-q", "-b", "other"]);
    assert!(history_changed(&rx));
}

#[test]
fn fires_after_pack_refs() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(dir.path(), &["pack-refs", "--all"]);
    assert!(history_changed(&rx));
}

#[test]
fn a_merge_or_rebase_started_or_ended_elsewhere_changes_the_history() {
    for name in ["MERGE_HEAD", "rebase-merge", "rebase-apply"] {
        let dir = repo_with_one_commit();
        let repo = GixRepository::open(dir.path()).unwrap();
        let (_watcher, rx) = watch(&repo);
        while rx.recv_timeout(Duration::from_millis(800)).is_ok() {}
        let path = dir.path().join(".git").join(name);
        match name {
            "MERGE_HEAD" => std::fs::write(&path, "x").unwrap(),
            _ => std::fs::create_dir(&path).unwrap(),
        }
        assert!(history_changed(&rx), "{name}");
    }
}

#[test]
fn a_remote_added_elsewhere_is_seen() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(dir.path(), &["remote", "add", "origin", "/srv/a"]);
    assert!(history_changed(&rx));
}
