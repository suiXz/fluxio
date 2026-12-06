mod common;

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use common::{git, make_demo};
use fluxio_git::{GixRepository, RepositoryWatcher};

fn repo_with_one_commit() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "first"],
    );
    dir
}

fn watch(repo: &GixRepository) -> (RepositoryWatcher, mpsc::Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    let watcher = RepositoryWatcher::start(repo, move || {
        let _ = tx.send(());
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    (watcher, rx)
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
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
}

#[test]
fn ignores_index_and_working_tree_changes() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    std::fs::write(dir.path().join("file.txt"), "hello\n").unwrap();
    git(dir.path(), &["add", "file.txt"]);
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
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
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
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
}

#[test]
fn fires_after_pack_refs() {
    let dir = repo_with_one_commit();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    git(dir.path(), &["pack-refs", "--all"]);
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
}
