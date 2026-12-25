//! Taking some files of a stash.

mod common;

use std::path::Path;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::programs::TerminalEnv;

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

struct Repo {
    dir: tempfile::TempDir,
    stash: CommitId,
}

/// "a.txt", "b.txt" and "gone.txt" are committed; the stash changes the first two, deletes the
/// third, and has two new files.
fn open() -> Repo {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    for name in ["a.txt", "b.txt", "gone.txt"] {
        std::fs::write(repo.join(name), LINES).unwrap();
    }
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", "first"]);
    std::fs::write(repo.join("a.txt"), LINES.replace('2', "two")).unwrap();
    std::fs::write(repo.join("b.txt"), LINES.replace('2', "two")).unwrap();
    std::fs::remove_file(repo.join("gone.txt")).unwrap();
    std::fs::create_dir(repo.join("d")).unwrap();
    std::fs::write(repo.join("d/\u{e9} [n].txt"), "new\n").unwrap();
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    git(repo, &["stash", "push", "-q", "-u", "-m", "all"]);
    let stash = CommitId::new(git(repo, &["rev-parse", "stash"]).trim());
    Repo { dir, stash }
}

impl Repo {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn take(&self, paths: &[&str]) -> Result<(), GitFailure> {
        let user = Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.root().to_path_buf(),
        };
        let action = GitAction::TakeFromStash {
            stash: self.stash.clone(),
            paths: paths.iter().map(|path| path.to_string()).collect(),
        };
        let before = git(self.root(), &["stash", "list", "--format=%H"]);
        let done = user.run(&action);
        let after = git(self.root(), &["stash", "list", "--format=%H"]);
        assert_eq!(before, after);
        assert!(!self.root().join(".git/fluxio-stash-index").exists());
        done
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.root().join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.root().join(name)).unwrap()
    }

    fn status(&self) -> Vec<String> {
        let args = [
            "-c",
            "core.quotePath=false",
            "status",
            "--porcelain",
            "-uall",
        ];
        let status = std::process::Command::new("git")
            .current_dir(self.root())
            .args(args)
            .output()
            .unwrap();
        let status = String::from_utf8(status.stdout).unwrap();
        status.lines().map(str::to_owned).collect()
    }
}

#[test]
fn only_the_chosen_files_come() {
    let repo = open();
    repo.take(&["a.txt"]).unwrap();
    assert_eq!(repo.status(), [" M a.txt"]);
    repo.take(&["gone.txt", "d/\u{e9} [n].txt"]).unwrap();
    let expected = [" M a.txt", " D gone.txt", "?? \"d/\u{e9} [n].txt\""];
    assert_eq!(repo.status(), expected);
    assert_eq!(repo.read("d/\u{e9} [n].txt"), "new\n");
}

#[test]
fn a_file_is_merged_with_what_was_committed_since() {
    let repo = open();
    repo.write("a.txt", &LINES.replace('8', "eight"));
    git(repo.root(), &["commit", "-q", "-am", "since"]);
    // Another file staged stays so.
    repo.write("staged.txt", "x\n");
    git(repo.root(), &["add", "staged.txt"]);
    repo.take(&["a.txt"]).unwrap();
    let both = LINES.replace('2', "two").replace('8', "eight");
    assert_eq!(repo.read("a.txt"), both);
    assert_eq!(repo.status(), [" M a.txt", "A  staged.txt"]);
}

#[test]
fn the_same_lines_committed_since_are_in_conflict() {
    let repo = open();
    repo.write("a.txt", &LINES.replace('2', "deux"));
    git(repo.root(), &["commit", "-q", "-am", "since"]);
    let failure = repo.take(&["a.txt", "b.txt"]).unwrap_err();
    assert!(failure.done);
    assert_eq!(failure.files, ["a.txt"]);
    assert_eq!(repo.status()[0], "UU a.txt");
}

#[test]
fn a_file_with_changes_is_left_alone() {
    let repo = open();
    repo.write("a.txt", "mine\n");
    let refused = repo.take(&["a.txt", "b.txt"]).unwrap_err().problem;
    assert_eq!(refused, Some(GitProblem::ChangedHere(vec!["a.txt".into()])));
    assert_eq!(repo.status(), [" M a.txt"]);
    assert_eq!(repo.read("a.txt"), "mine\n");
    // It does not keep the others from coming.
    repo.take(&["b.txt"]).unwrap();
}

#[test]
fn a_new_file_never_replaces_another() {
    let repo = open();
    repo.write("other.txt", "mine\n");
    let refused = repo.take(&["other.txt", "a.txt"]).unwrap_err().problem;
    let there = GitProblem::AlreadyThere(vec!["other.txt".into()]);
    assert_eq!(refused, Some(there));
    assert_eq!(repo.read("other.txt"), "mine\n");
    assert_eq!(repo.status(), ["?? other.txt"]);
    let refused = repo.take(&["unknown.txt"]).unwrap_err().problem;
    let unknown = GitProblem::NotInCommit(vec!["unknown.txt".into()]);
    assert_eq!(refused, Some(unknown));
}
