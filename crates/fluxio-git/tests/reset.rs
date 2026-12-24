mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::reset::ResetMode;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    user: Git,
}

/// A repository on `main` with two commits: `a.txt`, then `b.txt`.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.test"]);
    write_commit(&root, "a.txt", "one\ntwo\nthree\nfour\nfive\n", "First");
    write_commit(&root, "b.txt", "b\n", "Second");
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.clone(),
    };
    Fixture {
        _dir: dir,
        root,
        user,
    }
}

fn write_commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-q", "-m", message]);
}

impl Fixture {
    fn id(&self, rev: &str) -> CommitId {
        CommitId::new(git(&self.root, &["rev-parse", rev]))
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.root, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }

    /// What is staged, and what is not: tells a file staged by halves.
    fn changes(&self) -> [String; 2] {
        [&["diff", "--cached"][..], &["diff"]].map(|args| git(&self.root, args))
    }

    /// `a.txt` changed, with only its first change staged.
    fn stage_by_halves(&self) {
        self.write("a.txt", "ONE\ntwo\nthree\nfour\nfive\n");
        git(&self.root, &["add", "a.txt"]);
        self.write("a.txt", "ONE\ntwo\nthree\nfour\nFIVE\n");
    }
}

fn move_head(from: Option<CommitId>, to: Option<CommitId>) -> GitAction {
    GitAction::MoveHead {
        branch: "main".into(),
        from,
        to,
    }
}

#[test]
fn taking_a_commit_back_gives_the_index_it_was_made_from() {
    let fixture = fixture();
    let before = fixture.id("HEAD");
    fixture.stage_by_halves();
    let changes = fixture.changes();
    let message = "Half".to_owned();
    fixture.user.run(&GitAction::Commit { message }).unwrap();
    let back = move_head(Some(fixture.id("HEAD")), Some(before.clone()));
    fixture.user.run(&back).unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.changes(), changes);
}

#[test]
fn taking_an_amend_back_gives_the_first_commit_and_the_staged_files() {
    let fixture = fixture();
    let before = fixture.id("HEAD");
    fixture.stage_by_halves();
    let changes = fixture.changes();
    let action = GitAction::Amend {
        message: "Second, better".into(),
        head: before.clone(),
    };
    fixture.user.run(&action).unwrap();
    let back = move_head(Some(fixture.id("HEAD")), Some(before.clone()));
    fixture.user.run(&back).unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.changes(), changes);
}

#[test]
fn the_first_commit_is_taken_back_and_put_again() {
    let fixture = fixture();
    git(&fixture.root, &["reset", "-q", "--hard", "HEAD~1"]);
    let first = fixture.id("HEAD");
    fixture
        .user
        .run(&move_head(Some(first.clone()), None))
        .unwrap();
    assert_eq!(fixture.status(), ["A  a.txt"]);
    let again = move_head(None, Some(first.clone()));
    fixture.user.run(&again).unwrap();
    assert_eq!(fixture.id("main"), first);
    assert!(fixture.status().is_empty());
    let error = fixture.user.run(&again).unwrap_err();
    assert_eq!(error.problem, Some(GitProblem::HeadMoved));
}

#[test]
fn a_commit_is_not_taken_back_once_the_branch_has_moved() {
    let fixture = fixture();
    let (first, second) = (fixture.id("HEAD~1"), fixture.id("HEAD"));
    let error = fixture.user.run(&move_head(Some(first.clone()), None));
    assert_eq!(error.unwrap_err().problem, Some(GitProblem::HeadMoved));
    git(&fixture.root, &["switch", "-q", "-c", "other"]);
    let error = fixture
        .user
        .run(&move_head(Some(second.clone()), Some(first)));
    assert_eq!(error.unwrap_err().problem, Some(GitProblem::HeadMoved));
    assert_eq!(fixture.id("HEAD"), second);
}

fn reset_to(fixture: &Fixture, to: &str, mode: ResetMode) -> GitAction {
    GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id("HEAD"),
        to: fixture.id(to),
        mode,
    }
}

/// Runs a reset, then gives the action that undoes it.
fn reset(fixture: &Fixture, to: &str, mode: ResetMode) -> GitAction {
    let (before, target) = (fixture.id("HEAD"), fixture.id(to));
    let action = reset_to(fixture, to, mode);
    let kept = fixture.user.run_keeping(&action, &AtomicBool::new(false));
    let kept = kept.unwrap();
    assert!(kept.undoes(mode));
    assert_eq!(fixture.id("main"), target);
    GitAction::UndoReset {
        branch: "main".into(),
        from: fixture.id("HEAD"),
        to: before,
        mode,
        kept,
    }
}

#[test]
fn a_reset_keeps_the_changes_staged_or_not_or_takes_them_out() {
    for (mode, status) in [
        (ResetMode::Soft, &["A  b.txt"][..]),
        (ResetMode::Mixed, &["?? b.txt"]),
        (ResetMode::Keep, &[]),
    ] {
        let fixture = fixture();
        let before = fixture.id("HEAD");
        let undo = reset(&fixture, "HEAD~1", mode);
        assert_eq!(fixture.status(), status, "{mode:?}");
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.id("main"), before);
        assert!(fixture.status().is_empty(), "{mode:?}");
        assert!(fixture.root.join("b.txt").exists());
    }
}

#[test]
fn undoing_a_reset_gives_back_a_file_staged_by_halves() {
    for mode in ResetMode::ALL {
        let fixture = fixture();
        fixture.stage_by_halves();
        let changes = fixture.changes();
        let undo = reset(&fixture, "HEAD~1", mode);
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.changes(), changes, "{mode:?}");
    }
}

#[test]
fn undoing_a_reset_never_loses_a_file_staged_since() {
    let fixture = fixture();
    let undo = reset(&fixture, "HEAD~1", ResetMode::Mixed);
    let after = fixture.id("HEAD");
    fixture.write("a.txt", "staged since\n");
    git(&fixture.root, &["add", "a.txt"]);
    let error = fixture.user.run(&undo).unwrap_err();
    assert_eq!(error.problem, Some(GitProblem::IndexChanged));
    assert_eq!(fixture.id("HEAD"), after);
    assert_eq!(fixture.status(), ["M  a.txt", "?? b.txt"]);
}

#[test]
fn a_reset_that_would_lose_a_change_is_refused_by_git() {
    let fixture = fixture();
    fixture.write("b.txt", "changed\n");
    let action = reset_to(&fixture, "HEAD~1", ResetMode::Keep);
    let before = fixture.id("HEAD");
    let error = fixture.user.run_keeping(&action, &AtomicBool::new(false));
    assert!(error.is_err());
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.status(), [" M b.txt"]);
}

#[test]
fn a_reset_works_with_a_split_or_a_sparse_index() {
    for setup in [
        &["update-index", "--split-index"][..],
        &["sparse-checkout", "set", "--cone", "--sparse-index"],
    ] {
        let fixture = fixture();
        git(&fixture.root, setup);
        fixture.stage_by_halves();
        let changes = fixture.changes();
        let undo = reset(&fixture, "HEAD~1", ResetMode::Mixed);
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.changes(), changes, "{setup:?}");
    }
}
