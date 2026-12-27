mod common;

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use common::{git, make_demo};
use fluxio_core::{ChangeArea, RepositoryReader};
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

/// Writes a file, with its folders.
fn write(dir: &Path, name: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "hello\n").unwrap();
}

/// Waits for the end of what is being reported.
fn settle(rx: &mpsc::Receiver<RepoChange>) {
    while rx.recv_timeout(Duration::from_millis(800)).is_ok() {}
}

/// Whether nothing is reported for longer than a change needs.
fn stays_quiet(rx: &mpsc::Receiver<RepoChange>) -> bool {
    rx.recv_timeout(Duration::from_millis(1500)) == Err(RecvTimeoutError::Timeout)
}

/// Whether writing a file is reported as a change of the files.
fn saving_is_seen(dir: &Path, name: &str, rx: &mpsc::Receiver<RepoChange>) -> bool {
    settle(rx);
    write(dir, name);
    rx.recv_timeout(Duration::from_secs(5)) == Ok(RepoChange::Files)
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
    // macOS may still report the first commit.
    settle(&rx);
    git(dir.path(), &["add", "file.txt"]);
    let first = rx.recv_timeout(Duration::from_secs(5));
    assert_eq!(first, Ok(RepoChange::Files));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(rx.try_iter().all(|change| change == RepoChange::Files));
}

#[test]
fn saving_a_file_in_a_folder_changes_the_files() {
    let dir = repo_with_one_commit();
    write(dir.path(), "src/deep/file.txt");
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    assert!(saving_is_seen(dir.path(), "src/deep/file.txt", &rx));
}

#[test]
fn a_folder_made_moved_or_made_again_is_followed_too() {
    let dir = repo_with_one_commit();
    let root = dir.path();
    let repo = GixRepository::open(root).unwrap();
    let (_watcher, rx) = watch(&repo);
    write(root, "src/deep/file.txt");
    assert!(saving_is_seen(root, "src/deep/other.txt", &rx), "made");
    std::fs::rename(root.join("src"), root.join("lib")).unwrap();
    assert!(saving_is_seen(root, "lib/deep/file.txt", &rx), "moved");
    write(root, "src/deep/file.txt");
    assert!(
        saving_is_seen(root, "src/deep/other.txt", &rx),
        "made again"
    );
    assert!(
        saving_is_seen(root, "lib/deep/other.txt", &rx),
        "still there"
    );
    std::fs::remove_dir_all(root.join("lib")).unwrap();
    write(root, "lib/deep/file.txt");
    assert!(saving_is_seen(root, "lib/deep/other.txt", &rx), "replaced");
}

#[test]
fn what_git_ignores_changes_nothing() {
    let dir = repo_with_one_commit();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), "/target/\n*.log\n").unwrap();
    write(root, "target/debug/program");
    let repo = GixRepository::open(root).unwrap();
    let (_watcher, rx) = watch(&repo);
    settle(&rx);
    write(root, "target/debug/program");
    write(root, "target/release/program");
    write(root, "today.log");
    assert!(stays_quiet(&rx));
}

#[test]
fn a_file_followed_by_git_counts_even_where_the_rest_is_ignored() {
    let dir = repo_with_one_commit();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), "/vendor/\n").unwrap();
    write(root, "vendor/deep/kept.txt");
    git(root, &["add", "-f", "vendor/deep/kept.txt"]);
    let repo = GixRepository::open(root).unwrap();
    let (_watcher, rx) = watch(&repo);
    assert!(saving_is_seen(root, "vendor/deep/kept.txt", &rx));
    settle(&rx);
    write(root, "vendor/deep/other.txt");
    assert!(stays_quiet(&rx));
}

#[test]
fn a_folder_that_is_no_longer_ignored_is_followed() {
    let dir = repo_with_one_commit();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), "/notes/\n").unwrap();
    write(root, "notes/deep/file.txt");
    let repo = GixRepository::open(root).unwrap();
    let (_watcher, rx) = watch(&repo);
    settle(&rx);
    std::fs::write(root.join(".gitignore"), "").unwrap();
    assert!(saving_is_seen(root, "notes/deep/file.txt", &rx));
}

// Otherwise each reading would call for another one, without end.
#[test]
fn reading_the_repository_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    write(&demo, "src/new.txt");
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    let repo = GixRepository::open(&demo).unwrap();
    let (_watcher, rx) = watch(&repo);
    settle(&rx);
    let commits = repo.commits().unwrap();
    repo.refs().unwrap();
    repo.commit_details(&commits[0].id).unwrap();
    let changes = repo.working_changes().unwrap();
    assert!(!changes.unstaged.is_empty());
    for change in &changes.unstaged {
        let area = ChangeArea::Unstaged;
        repo.working_file_diff(area, &change.path).unwrap();
    }
    assert!(stays_quiet(&rx));
}

#[test]
fn objects_written_by_git_change_nothing() {
    let dir = repo_with_one_commit();
    std::fs::create_dir_all(dir.path().join(".git/objects/ab")).unwrap();
    let repo = GixRepository::open(dir.path()).unwrap();
    let (_watcher, rx) = watch(&repo);
    settle(&rx);
    std::fs::write(dir.path().join(".git/objects/ab/cdef"), "x").unwrap();
    std::fs::write(dir.path().join(".git/index.lock"), "x").unwrap();
    assert!(stays_quiet(&rx));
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
    // macOS may still report the first commit.
    settle(&rx);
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
        settle(&rx);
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
