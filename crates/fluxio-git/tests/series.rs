//! Cherry-picks and reverts of several commits at once.

mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_core::{CommitId, Operation, OperationKind, RepositoryReader, Series, Stop};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    user: Git,
}

/// `side` has four commits after `main~1`: One, Two, Three and Four; `main` changes the file of Two.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("series");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.test"]);
    write_commit(&root, "two.txt", "start\n", "Start");
    git(&root, &["switch", "-q", "-c", "side"]);
    write_commit(&root, "one.txt", "1\n", "One");
    write_commit(&root, "two.txt", "2\n", "Two");
    write_commit(&root, "three.txt", "3\n", "Three");
    write_commit(&root, "four.txt", "4\n", "Four");
    git(&root, &["switch", "-q", "main"]);
    write_commit(&root, "two.txt", "main\n", "Main");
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
    fn ids(&self, revs: &[&str]) -> Vec<CommitId> {
        let id = |rev: &&str| CommitId::new(git(&self.root, &["rev-parse", rev]));
        revs.iter().map(id).collect()
    }

    fn pick(&self, revs: &[&str]) -> GitAction {
        GitAction::CherryPick {
            commits: self.ids(revs),
            mainline: None,
        }
    }

    fn revert(&self, revs: &[&str]) -> GitAction {
        GitAction::Revert {
            commits: self.ids(revs),
            mainline: None,
        }
    }

    /// One, Two, Three and Four on main: Two meets a conflict.
    fn stop_on_two(&self) {
        let failure = self.user.run(&self.pick(ALL)).unwrap_err();
        assert!(failure.done, "{}", failure.message);
        assert_eq!(failure.files, ["two.txt"]);
    }

    fn resolve_two(&self) {
        std::fs::write(self.root.join("two.txt"), "both\n").unwrap();
        git(&self.root, &["add", "two.txt"]);
    }

    fn operation(&self) -> Option<Operation> {
        let repo = GixRepository::open(&self.root).unwrap();
        repo.operation().unwrap()
    }

    /// Subjects of the commits, oldest first.
    fn history(&self) -> Vec<String> {
        let log = git(&self.root, &["log", "--reverse", "--format=%s"]);
        log.lines().map(str::to_owned).collect()
    }

    /// Runs git as a user would in a terminal, whatever it answers.
    fn terminal(&self, args: &[&str]) {
        std::process::Command::new("git")
            .current_dir(&self.root)
            .env("GIT_EDITOR", ":")
            .args(args)
            .output()
            .unwrap();
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }

    fn text(&self, file: &str) -> String {
        std::fs::read_to_string(self.root.join(file)).unwrap()
    }
}

const ALL: &[&str] = &["side~3", "side~2", "side~1", "side"];
const PICK: OperationKind = OperationKind::CherryPick;
const REVERT: OperationKind = OperationKind::Revert;

#[test]
fn commits_are_copied_in_the_order_given() {
    let f = fixture();
    f.user.run(&f.pick(&["side~3", "side~1", "side"])).unwrap();
    assert_eq!(f.history(), ["Start", "Main", "One", "Three", "Four"]);
    assert_eq!(f.operation(), None);
}

#[test]
fn each_commit_is_undone_by_one_of_its_own() {
    let f = fixture();
    git(&f.root, &["switch", "-q", "side"]);
    f.user.run(&f.revert(&["side", "side~2"])).unwrap();
    let history = f.history();
    assert_eq!(history[5..], ["Revert \"Four\"", "Revert \"Two\""]);
    assert_eq!(f.text("two.txt"), "start\n");
}

#[test]
fn a_conflict_says_how_far_the_series_is() {
    let f = fixture();
    f.stop_on_two();
    let operation = f.operation().unwrap();
    assert_eq!(operation.kind, PICK);
    assert_eq!(operation.commit, f.ids(&["side~2"]).pop());
    assert_eq!(operation.series, Some(Series { done: 1, left: 2 }));
    assert_eq!(operation.stopped, None);
}

#[test]
fn continuing_goes_on_with_the_rest() {
    let f = fixture();
    f.stop_on_two();
    f.resolve_two();
    f.user.run(&GitAction::Continue(PICK)).unwrap();
    assert_eq!(
        f.history(),
        ["Start", "Main", "One", "Two", "Three", "Four"]
    );
    assert_eq!(f.operation(), None);
}

#[test]
fn a_skipped_commit_is_left_out_and_the_rest_goes_on() {
    let f = fixture();
    f.stop_on_two();
    f.user.run(&GitAction::SkipCommit(PICK)).unwrap();
    assert_eq!(f.history(), ["Start", "Main", "One", "Three", "Four"]);
}

#[test]
fn aborting_takes_the_whole_series_back() {
    let f = fixture();
    f.stop_on_two();
    f.user.run(&GitAction::Abort(PICK)).unwrap();
    assert_eq!(f.history(), ["Start", "Main"]);
    assert_eq!(f.operation(), None);
}

#[test]
fn a_kept_empty_commit_is_followed_by_the_rest() {
    let f = fixture();
    write_commit(&f.root, "one.txt", "1\n", "One already");
    let failure = f.user.run(&f.pick(&["side~3", "side~1"])).unwrap_err();
    assert!(!failure.done);
    f.user.run(&GitAction::KeepEmpty).unwrap();
    assert_eq!(
        f.history(),
        ["Start", "Main", "One already", "One", "Three"]
    );
    assert_eq!(f.operation(), None);
}

#[test]
fn a_conflict_after_a_kept_empty_commit_waits_for_the_files() {
    let f = fixture();
    write_commit(&f.root, "one.txt", "1\n", "One already");
    f.user.run(&f.pick(ALL)).unwrap_err();
    let failure = f.user.run(&GitAction::KeepEmpty).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["two.txt"]);
}

#[test]
fn a_commit_made_by_hand_in_the_middle_leaves_the_rest_to_do() {
    let f = fixture();
    f.stop_on_two();
    f.resolve_two();
    git(&f.root, &["commit", "-q", "-m", "Mine"]);
    let operation = f.operation().unwrap();
    assert_eq!(operation.stopped, Some(Stop::Between));
    assert_eq!(operation.series, Some(Series { done: 2, left: 2 }));
    f.user.run(&GitAction::Continue(PICK)).unwrap();
    let history = f.history();
    assert_eq!(history, ["Start", "Main", "One", "Mine", "Three", "Four"]);
}

#[test]
fn a_changed_file_of_the_series_is_refused_before_anything_runs() {
    for file in ["three.txt", "two.txt"] {
        let f = fixture();
        f.write(file, "in progress\n");
        let failure = f.user.run(&f.pick(ALL)).unwrap_err();
        let files = vec![file.to_owned()];
        assert_eq!(
            failure.problem,
            Some(GitProblem::ChangedFilesInSeries(files))
        );
        assert_eq!(f.history(), ["Start", "Main"]);
        assert_eq!(f.operation(), None);
        assert_eq!(f.text(file), "in progress\n");
    }
}

#[test]
fn a_changed_file_out_of_the_series_is_kept() {
    let f = fixture();
    f.write("two.txt", "in progress\n");
    f.write("naïve name.txt", "new\n");
    f.user.run(&f.pick(&["side~3", "side"])).unwrap();
    assert_eq!(f.history(), ["Start", "Main", "One", "Four"]);
    assert_eq!(f.text("two.txt"), "in progress\n");
}

#[test]
fn going_on_never_loses_a_commit_blocked_by_a_changed_file() {
    for action in [GitAction::Continue(PICK), GitAction::SkipCommit(PICK)] {
        let f = fixture();
        f.stop_on_two();
        if action == GitAction::Continue(PICK) {
            f.resolve_two();
        }
        f.write("three.txt", "in progress\n");
        let failure = f.user.run(&action).unwrap_err();
        let files = vec!["three.txt".to_owned()];
        assert_eq!(
            failure.problem,
            Some(GitProblem::ChangedFilesInSeries(files))
        );
        std::fs::remove_file(f.root.join("three.txt")).unwrap();
        f.user.run(&action).unwrap();
        let history = f.history();
        assert_eq!(history[history.len() - 2..], ["Three", "Four"]);
    }
}

#[test]
fn a_file_in_the_way_that_status_does_not_tell_takes_the_series_back() {
    let f = fixture();
    // `three.txt` is a folder here: only git sees that the commit cannot be written.
    std::fs::create_dir(f.root.join("three.txt")).unwrap();
    f.write("three.txt/kept", "mine\n");
    let failure = f.user.run(&f.pick(ALL[2..].as_ref())).unwrap_err();
    assert!(!failure.done);
    assert_eq!(f.history(), ["Start", "Main"]);
    assert_eq!(f.operation(), None);
    assert_eq!(f.text("three.txt/kept"), "mine\n");
}

#[test]
fn a_series_blocked_in_the_terminal_is_read_as_such() {
    let f = fixture();
    f.write("three.txt", "in progress\n");
    let ids = f.ids(&["side~3", "side~1", "side"]);
    let mut args = vec!["cherry-pick"];
    args.extend(ids.iter().map(CommitId::as_str));
    f.terminal(&args);
    let operation = f.operation().unwrap();
    assert_eq!(operation.kind, PICK);
    assert_eq!(operation.stopped, Some(Stop::Blocked(ids[1].clone())));
    assert_eq!(operation.series, Some(Series { done: 1, left: 1 }));
    let refused = f.user.run(&GitAction::Continue(PICK)).unwrap_err();
    assert_eq!(refused.problem, Some(GitProblem::SeriesBlocked));
    f.user.run(&GitAction::Abort(PICK)).unwrap();
    assert_eq!(f.history(), ["Start", "Main"]);
    assert_eq!(f.text("three.txt"), "in progress\n");
}

#[test]
fn a_series_of_reverts_is_told_from_one_of_cherry_picks() {
    let f = fixture();
    git(&f.root, &["switch", "-q", "side"]);
    f.write("one.txt", "in progress\n");
    let ids = f.ids(&["side", "side~3"]);
    f.terminal(&["revert", "--no-edit", ids[0].as_str(), ids[1].as_str()]);
    let operation = f.operation().unwrap();
    assert_eq!(operation.kind, REVERT);
    assert_eq!(operation.stopped, Some(Stop::Blocked(ids[1].clone())));
}

#[test]
fn a_series_with_a_merge_is_refused_before_anything_runs() {
    let f = fixture();
    git(&f.root, &["switch", "-q", "-c", "merged", "side~3"]);
    write_commit(&f.root, "other.txt", "other\n", "Other");
    git(&f.root, &["merge", "-q", "--no-ff", "-m", "Merge", "side"]);
    git(&f.root, &["switch", "-q", "main"]);
    let failure = f.user.run(&f.pick(&["side~3", "merged"])).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::MergeInSeries));
    assert_eq!(f.history(), ["Start", "Main"]);
}

#[test]
fn every_commit_of_a_series_must_be_an_id() {
    let f = fixture();
    let mut commits = f.ids(&["side"]);
    commits.push(CommitId::new("--quit"));
    let action = GitAction::CherryPick {
        commits,
        mainline: None,
    };
    let failure = f.user.run(&action).unwrap_err();
    assert!(matches!(failure.problem, Some(GitProblem::InvalidName(_))));
    assert_eq!(f.history(), ["Start", "Main"]);
}

#[test]
fn a_commit_alone_is_no_series() {
    let f = fixture();
    f.user.run(&f.pick(&["side~2"])).unwrap_err();
    let operation = f.operation().unwrap();
    assert_eq!(operation.series, None);
    assert_eq!(operation.stopped, None);
}

#[test]
fn a_new_series_leaves_the_blocked_one_as_it_is() {
    let f = fixture();
    f.write("three.txt", "in progress\n");
    let ids = f.ids(&["side~3", "side~1"]);
    f.terminal(&["cherry-pick", ids[0].as_str(), ids[1].as_str()]);
    let failure = f.user.run(&f.pick(&["side", "side~3"])).unwrap_err();
    assert!(!failure.done);
    assert_eq!(f.history(), ["Start", "Main", "One"]);
    let stopped = f.operation().unwrap().stopped;
    assert_eq!(stopped, Some(Stop::Blocked(ids[1].clone())));
}
