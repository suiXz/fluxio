//! The history is the same with the index of git (its file commit-graph) and without it.

mod common;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{git, make_demo};
use fluxio_core::{CommitId, History, RepositoryReader};
use fluxio_git::actions::Git;
use fluxio_git::commit_graph::{self, Barrier, CommitGraph};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::{FirstPart, GixRepository};

fn demo() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    (dir, demo)
}

/// Every commit with its parents and its date, in order.
fn listed(history: &History) -> Vec<(CommitId, Vec<CommitId>, i64)> {
    let parents = |row| history.parents(row).iter().map(|n| history.id(*n as usize));
    let rows = 0..history.len();
    rows.map(|row| (history.id(row), parents(row).collect(), history.time(row)))
        .collect()
}

fn read(demo: &Path) -> Vec<(CommitId, Vec<CommitId>, i64)> {
    listed(&GixRepository::open(demo).unwrap().history().unwrap())
}

fn index(demo: &Path) -> PathBuf {
    demo.join(".git/objects/info/commit-graph")
}

fn write_index(demo: &Path) {
    git(demo, &["commit-graph", "write", "--reachable"]);
    assert!(index(demo).exists());
}

/// A merge of three branches, then commits of the same second on two of them.
fn add_commits(demo: &Path) {
    git(demo, &["checkout", "-q", "-b", "wide", "topic/a"]);
    for name in ["one", "two", "three"] {
        git(demo, &["checkout", "-q", "-b", name, "topic/a"]);
        git(demo, &["commit", "-q", "--allow-empty", "-m", name]);
    }
    git(demo, &["checkout", "-q", "wide"]);
    git(demo, &["merge", "-q", "-m", "Wide", "one", "two", "three"]);
}

#[test]
fn the_history_is_the_same_with_the_index_of_git() {
    let (_dir, demo) = demo();
    add_commits(&demo);
    let without = read(&demo);
    write_index(&demo);
    assert_eq!(read(&demo), without);
}

#[test]
fn the_index_is_what_is_read() {
    let (dir, demo) = demo();
    let all = read(&demo);
    write_index(&demo);
    // Its file is gone: only the index still tells of it.
    let old = git(&demo, &["rev-list", "--max-parents=0", "main"]);
    let object = demo.join(".git/objects").join(&old[..2]).join(&old[2..]);
    std::fs::rename(&object, dir.path().join("away")).unwrap();
    assert_eq!(read(&demo), all);
}

#[test]
fn commits_made_after_the_index_are_there_too() {
    let (_dir, demo) = demo();
    write_index(&demo);
    add_commits(&demo);
    git(&demo, &["stash", "drop", "-q"]);
    let with = read(&demo);
    std::fs::remove_file(index(&demo)).unwrap();
    assert_eq!(with, read(&demo));
}

#[test]
fn a_damaged_index_is_left_aside() {
    let (_dir, demo) = demo();
    let all = read(&demo);
    write_index(&demo);
    let file = index(&demo);
    git(&demo, &["config", "core.fileMode", "false"]);
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&file, permissions).unwrap();
    std::fs::write(&file, b"CGPH nothing good").unwrap();
    assert_eq!(read(&demo), all);
}

#[test]
fn a_stash_keeps_a_single_parent_with_the_index() {
    let (_dir, demo) = demo();
    git(&demo, &["branch", "kept", "stash@{0}"]);
    let all = read(&demo);
    write_index(&demo);
    assert_eq!(read(&demo), all);
    let stash = CommitId::new(git(&demo, &["rev-parse", "stash@{0}"]));
    let (_, parents, _) = all.iter().find(|(id, ..)| *id == stash).unwrap();
    assert_eq!(parents.len(), 1);
}

/// The most recent commits as they are given first, then the whole.
fn in_two_times(demo: &Path, commits: usize) -> (Vec<History>, History) {
    let part = FirstPart {
        commits,
        after: Duration::ZERO,
    };
    let repo = GixRepository::open(demo).unwrap().with_first_part(part);
    let mut first = Vec::new();
    let whole = repo.history_in_two_times(None, &mut |history| first.push(history));
    (first, whole.unwrap())
}

#[test]
fn the_most_recent_commits_come_first() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let import: String = (0..600)
        .map(|i| {
            let time = 1_700_000_000 + i / 3;
            let branch = ["main", "side"][i % 2];
            format!(
                "commit refs/heads/{branch}\ncommitter T <t@example.test> {time} +0000\ndata 3\n{i:03}\n"
            )
        })
        .collect();
    let file = dir.path().join("import");
    std::fs::write(&file, import).unwrap();
    let import = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(dir.path())
        .stdin(File::open(&file).unwrap())
        .status();
    assert!(import.unwrap().success());

    let (first, whole) = in_two_times(dir.path(), 300);
    let [first] = first.as_slice() else {
        panic!("{} parts", first.len());
    };
    assert!(first.is_partial() && !whole.is_partial());
    assert_eq!((first.len(), whole.len()), (256, 600));
    assert_eq!(listed(first), listed(&whole)[..256]);

    // A history that is soon read comes in one time.
    let (first, whole) = in_two_times(dir.path(), 600);
    assert!(first.is_empty() && whole.len() == 600);
}

/// What is known of the index, with the history as it is now.
fn look(root: &Path) -> CommitGraph {
    let repo = GixRepository::open(root).unwrap();
    let (history, refs) = (repo.history().unwrap(), repo.refs().unwrap());
    commit_graph::read(root, &history, &refs).unwrap()
}

fn write(root: &Path) {
    let git = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_owned(),
    };
    git.write_commit_graph().unwrap();
}

#[test]
fn it_is_written_then_behind_then_up_to_date() {
    let (_dir, demo) = demo();
    let all = read(&demo);
    let before = look(&demo);
    assert_eq!((before.size, before.barrier), (None, None));
    assert!(before.commits > 0);
    assert_eq!(before.missing, before.commits);
    write(&demo);
    let after = look(&demo);
    let size = std::fs::metadata(index(&demo)).unwrap().len();
    assert_eq!((after.size, after.missing), (Some(size), 0));
    assert_eq!(read(&demo), all);
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "later"]);
    assert_eq!(look(&demo).missing, 1);
    write(&demo);
    assert_eq!(look(&demo).missing, 0);
}

#[test]
fn it_is_deleted_in_one_file_or_in_several() {
    let (_dir, demo) = demo();
    let all = read(&demo);
    commit_graph::delete(&demo).unwrap();
    write(&demo);
    commit_graph::delete(&demo).unwrap();
    assert_eq!(look(&demo).size, None);
    git(&demo, &["commit-graph", "write", "--reachable", "--split"]);
    let parts = demo.join(".git/objects/info/commit-graphs");
    assert!(parts.exists());
    let split = look(&demo);
    assert!(split.size.is_some());
    assert_eq!(split.missing, 0);
    commit_graph::delete(&demo).unwrap();
    assert!(!parts.exists());
    assert_eq!(look(&demo).size, None);
    assert_eq!(read(&demo), all);
}

#[test]
fn a_damaged_one_is_written_again() {
    let (_dir, demo) = demo();
    std::fs::create_dir_all(index(&demo).parent().unwrap()).unwrap();
    std::fs::write(index(&demo), b"CGPH nothing good").unwrap();
    let damaged = look(&demo);
    assert_eq!(damaged.size, Some(17));
    assert_eq!(damaged.missing, damaged.commits);
    write(&demo);
    assert_eq!(look(&demo).missing, 0);
}

#[test]
fn commits_on_no_branch_are_not_counted() {
    let (_dir, demo) = demo();
    git(&demo, &["checkout", "-q", "--detach"]);
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "alone"]);
    let before = look(&demo);
    write(&demo);
    assert_eq!(look(&demo).missing, 0);
    assert_eq!(look(&demo).commits, before.commits);
}

#[test]
fn worktrees_share_it() {
    let (dir, demo) = demo();
    let other = dir.path().join("other");
    git(
        &demo,
        &["worktree", "add", "-q", "--detach", other.to_str().unwrap()],
    );
    write(&other);
    let (here, there) = (look(&demo), look(&other));
    assert_eq!(here.missing, 0);
    assert_eq!(here.shared, there.shared);
    assert_eq!(here.size, there.size);
}

#[test]
fn what_keeps_git_from_using_it_is_told() {
    let (dir, demo) = demo();
    let shallow = dir.path().join("shallow");
    let address = format!("file://{}", demo.to_str().unwrap().replace('\\', "/"));
    git(
        dir.path(),
        &["clone", "-q", "--depth=1", &address, "shallow"],
    );
    assert_eq!(look(&shallow).barrier, Some(Barrier::Shallow));
    git(&demo, &["replace", "HEAD", "HEAD~1"]);
    assert_eq!(look(&demo).barrier, Some(Barrier::Replaced));
    git(&demo, &["replace", "-d", "HEAD"]);
    git(&demo, &["config", "core.commitGraph", "false"]);
    assert_eq!(look(&demo).barrier, Some(Barrier::TurnedOff));
}
