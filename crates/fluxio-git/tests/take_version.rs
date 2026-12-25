//! Taking a file as it is in a commit.

mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// Two commits: the second one changes `a.txt`, deletes `gone.txt` and adds `added.txt`.
fn repository() -> (tempfile::TempDir, PathBuf, Git) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "core.autocrlf", "false"]);
    write(&root, "a.txt", "first\n");
    write(&root, "gone.txt", "gone\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "first"]);
    write(&root, "a.txt", "second\n");
    write(&root, "added.txt", "added\n");
    git(&root, &["rm", "-q", "gone.txt"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "second"]);
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.clone(),
    };
    (dir, root, user)
}

fn take(root: &Path, commit: &str, path: &str, replace: bool) -> GitAction {
    GitAction::TakeVersion {
        commit: CommitId::new(git(root, &["rev-parse", commit])),
        paths: vec![path.into()],
        replace,
    }
}

fn status(root: &Path) -> Vec<String> {
    let status = git(root, &["status", "--porcelain", "-uall", "--no-renames"]);
    status.lines().map(str::to_owned).collect()
}

fn problem(user: &Git, action: &GitAction) -> Option<GitProblem> {
    user.run(action).unwrap_err().problem
}

#[test]
fn an_old_version_arrives_unstaged() {
    let (_dir, root, user) = repository();
    user.run(&take(&root, "HEAD~1", "a.txt", false)).unwrap();
    assert_eq!(read(&root, "a.txt"), "first\n");
    assert_eq!(status(&root), [" M a.txt"]);
}

#[test]
fn a_deleted_file_comes_back_as_a_new_one() {
    let (_dir, root, user) = repository();
    user.run(&take(&root, "HEAD~1", "gone.txt", false)).unwrap();
    assert_eq!(read(&root, "gone.txt"), "gone\n");
    assert_eq!(status(&root), ["?? gone.txt"]);
}

#[test]
fn a_file_the_commit_does_not_have_is_not_deleted() {
    let (_dir, root, user) = repository();
    let refused = problem(&user, &take(&root, "HEAD~1", "added.txt", true));
    let files = vec!["added.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::NotInCommit(files)));
    assert_eq!(read(&root, "added.txt"), "added\n");
}

#[test]
fn changes_are_only_replaced_when_asked() {
    let (_dir, root, user) = repository();
    write(&root, "a.txt", "mine\n");
    let files = vec!["a.txt".to_owned()];
    let refused = problem(&user, &take(&root, "HEAD~1", "a.txt", false));
    assert_eq!(refused, Some(GitProblem::ChangedHere(files.clone())));
    // Staged changes are changes too.
    git(&root, &["add", "a.txt"]);
    let refused = problem(&user, &take(&root, "HEAD~1", "a.txt", false));
    assert_eq!(refused, Some(GitProblem::ChangedHere(files)));
    assert_eq!(read(&root, "a.txt"), "mine\n");
    user.run(&take(&root, "HEAD~1", "a.txt", true)).unwrap();
    assert_eq!(read(&root, "a.txt"), "first\n");
}

#[test]
fn new_files_are_changes_even_when_they_are_ignored() {
    let (_dir, root, user) = repository();
    write(&root, "gone.txt", "mine\n");
    for ignored in ["", "gone.txt\n"] {
        write(&root, ".git/info/exclude", ignored);
        let refused = problem(&user, &take(&root, "HEAD~1", "gone.txt", false));
        let files = vec!["gone.txt".to_owned()];
        assert_eq!(refused, Some(GitProblem::ChangedHere(files)));
    }
    assert_eq!(read(&root, "gone.txt"), "mine\n");
}

#[test]
fn a_file_deleted_here_has_nothing_to_lose() {
    let (_dir, root, user) = repository();
    std::fs::remove_file(root.join("a.txt")).unwrap();
    user.run(&take(&root, "HEAD~1", "a.txt", false)).unwrap();
    assert_eq!(read(&root, "a.txt"), "first\n");
}

#[test]
fn a_folder_never_makes_way_for_a_file() {
    let (_dir, root, user) = repository();
    write(&root, "gone.txt/inside.txt", "mine\n");
    let refused = problem(&user, &take(&root, "HEAD~1", "gone.txt", true));
    let files = vec!["gone.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::NameTaken(files)));
    assert_eq!(read(&root, "gone.txt/inside.txt"), "mine\n");
}

#[test]
fn a_file_never_makes_way_for_a_folder() {
    let (_dir, root, user) = repository();
    write(&root, "folder/f.txt", "deep\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "third"]);
    git(&root, &["rm", "-q", "-r", "folder"]);
    git(&root, &["commit", "-q", "-m", "fourth"]);
    write(&root, "folder", "mine\n");
    let refused = problem(&user, &take(&root, "HEAD~1", "folder/f.txt", true));
    let files = vec!["folder/f.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::NameTaken(files)));
    assert_eq!(read(&root, "folder"), "mine\n");
}

#[test]
fn names_are_taken_literally() {
    let (_dir, root, user) = repository();
    write(&root, "[ab].txt", "one\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "third"]);
    write(&root, "[ab].txt", "two\n");
    write(&root, "a.txt", "mine\n");
    git(&root, &["commit", "-q", "-am", "fourth"]);
    user.run(&take(&root, "HEAD~1", "[ab].txt", false)).unwrap();
    assert_eq!(read(&root, "[ab].txt"), "one\n");
    assert_eq!(read(&root, "a.txt"), "mine\n");
}

#[test]
fn a_file_out_of_a_sparse_checkout_can_be_taken() {
    let (_dir, root, user) = repository();
    write(&root, "far/f.txt", "far\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "third"]);
    git(&root, &["sparse-checkout", "set", "--cone", "near"]);
    assert!(!root.join("far/f.txt").exists());
    user.run(&take(&root, "HEAD", "far/f.txt", false)).unwrap();
    assert_eq!(read(&root, "far/f.txt"), "far\n");
}

#[test]
fn a_commit_like_an_option_never_reaches_git() {
    let (_dir, _root, user) = repository();
    let action = GitAction::TakeVersion {
        commit: CommitId::new("--staged"),
        paths: vec!["a.txt".into()],
        replace: true,
    };
    assert!(matches!(
        problem(&user, &action),
        Some(GitProblem::InvalidName(_))
    ));
}
