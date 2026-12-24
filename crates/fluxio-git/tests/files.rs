mod common;

use std::path::Path;

use common::{git, make_demo};
use fluxio_core::RepositoryReader;
use fluxio_git::GixRepository;

fn tracked(dir: &Path) -> Vec<String> {
    let repo = GixRepository::open(dir).unwrap();
    repo.tracked_files().unwrap()
}

/// An empty repository on `main`.
fn new_repo(args: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &[&["init", "-q", "-b", "main"], args].concat());
    dir
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
}

#[test]
fn the_list_is_the_one_of_git() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let expected = git(&demo, &["ls-files", "-z"]);
    let expected: Vec<&str> = expected.split_terminator('\0').collect();
    assert!(!expected.is_empty());
    assert_eq!(tracked(&demo), expected);
}

#[test]
fn an_added_file_is_listed_before_its_commit_and_accents_are_kept() {
    let repo = new_repo(&[]);
    assert!(tracked(repo.path()).is_empty());
    write(repo.path(), "été.txt", "a");
    write(repo.path(), "untracked.txt", "a");
    git(repo.path(), &["add", "été.txt"]);
    assert_eq!(tracked(repo.path()), ["été.txt"]);
}

#[test]
fn a_file_in_conflict_is_listed_once() {
    let repo = new_repo(&[]);
    let dir = repo.path();
    let commit = |text: &str| {
        write(dir, "a.txt", text);
        git(dir, &["add", "a.txt"]);
        git(dir, &["commit", "-q", "-m", text]);
    };
    commit("base");
    git(dir, &["switch", "-q", "-c", "other"]);
    commit("other");
    git(dir, &["switch", "-q", "main"]);
    commit("main");
    let merge = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.test"])
        .args(["merge", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    assert_eq!(git(dir, &["ls-files", "-u"]).lines().count(), 3);
    assert_eq!(tracked(dir), ["a.txt"]);
}

#[test]
fn a_submodule_is_not_a_file() {
    let repo = new_repo(&[]);
    let dir = repo.path();
    git(dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    let head = git(dir, &["rev-parse", "HEAD"]);
    let entry = format!("160000,{head},vendor/lib");
    git(dir, &["update-index", "--add", "--cacheinfo", &entry]);
    write(dir, "a.txt", "a");
    git(dir, &["add", "a.txt"]);
    assert_eq!(tracked(dir), ["a.txt"]);
}

#[test]
fn a_bare_repository_has_no_file() {
    let repo = new_repo(&["--bare"]);
    assert!(tracked(repo.path()).is_empty());
}
