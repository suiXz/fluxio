mod common;

use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_core::{CommitId, Operation, OperationKind, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem, MergeMode};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    user: Git,
}

/// The demo, with `main` and `side` both changing the README.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["stash", "--include-untracked"]);
    git(&demo, &["switch", "-q", "-c", "side"]);
    write_commit(&demo, "README.md", "side\n", "Side readme");
    write_commit(&demo, "side.txt", "side\n", "Side file");
    git(&demo, &["switch", "-q", "main"]);
    write_commit(&demo, "README.md", "main\n", "Main readme");
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: demo.clone(),
    };
    Fixture {
        _dir: dir,
        demo,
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
        CommitId::new(git(&self.demo, &["rev-parse", rev]))
    }

    fn operation(&self) -> Option<Operation> {
        let repo = GixRepository::open(&self.demo).unwrap();
        repo.operation().unwrap()
    }

    fn subject(&self) -> String {
        git(&self.demo, &["log", "-1", "--format=%s"])
    }

    fn clean(&self) -> bool {
        git(&self.demo, &["status", "--porcelain"]).is_empty()
    }
}

#[test]
fn a_cherry_pick_stopped_on_a_conflict_is_read() {
    let fixture = fixture();
    let picked = fixture.id("side~1");
    let args = ["-c", "core.editor=:", "cherry-pick", picked.as_str()];
    let output = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let operation = fixture.operation().unwrap();
    assert_eq!(operation.kind, OperationKind::CherryPick);
    assert_eq!(operation.commit, Some(picked));
}

#[test]
fn a_revert_stopped_on_a_conflict_is_read() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "side"]);
    write_commit(&fixture.demo, "README.md", "later\n", "Later readme");
    let reverted = fixture.id("HEAD~2");
    let output = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(["revert", "--no-edit", reverted.as_str()])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let operation = fixture.operation().unwrap();
    assert_eq!(operation.kind, OperationKind::Revert);
    assert_eq!(operation.commit, Some(reverted));
}

#[test]
fn aborting_a_cherry_pick_puts_the_branch_back() {
    let fixture = fixture();
    let before = fixture.id("main");
    let _ = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(["cherry-pick", fixture.id("side~1").as_str()])
        .output();
    let kind = OperationKind::CherryPick;
    fixture.user.run(&GitAction::Abort(kind)).unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(fixture.id("main"), before);
    assert!(fixture.clean());
}

#[test]
fn continuing_a_resolved_cherry_pick_commits_it() {
    let fixture = fixture();
    let _ = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(["cherry-pick", fixture.id("side~1").as_str()])
        .output();
    std::fs::write(fixture.demo.join("README.md"), "both\n").unwrap();
    git(&fixture.demo, &["add", "README.md"]);
    let kind = OperationKind::CherryPick;
    fixture.user.run(&GitAction::Continue(kind)).unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(fixture.subject(), "Side readme");
}

#[test]
fn an_empty_cherry_pick_can_be_skipped_or_kept() {
    for keep in [false, true] {
        let fixture = fixture();
        git(&fixture.demo, &["switch", "-q", "side"]);
        write_commit(&fixture.demo, "README.md", "main\n", "Same as main");
        git(&fixture.demo, &["switch", "-q", "main"]);
        let before = fixture.id("main");
        let _ = std::process::Command::new("git")
            .current_dir(&fixture.demo)
            .args(["cherry-pick", fixture.id("side").as_str()])
            .output();
        assert_eq!(fixture.operation().unwrap().kind, OperationKind::CherryPick);
        let action = match keep {
            true => GitAction::KeepEmpty,
            false => GitAction::SkipCommit(OperationKind::CherryPick),
        };
        fixture.user.run(&action).unwrap();
        assert_eq!(fixture.operation(), None);
        match keep {
            true => assert_eq!(fixture.id("main~1"), before),
            false => assert_eq!(fixture.id("main"), before),
        }
    }
}

#[test]
fn aborting_a_revert_puts_the_branch_back() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "side"]);
    write_commit(&fixture.demo, "README.md", "later\n", "Later readme");
    let before = fixture.id("side");
    let _ = std::process::Command::new("git")
        .current_dir(&fixture.demo)
        .args(["revert", "--no-edit", fixture.id("HEAD~2").as_str()])
        .output();
    let kind = OperationKind::Revert;
    fixture.user.run(&GitAction::Abort(kind)).unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(fixture.id("side"), before);
}

#[test]
fn a_cherry_pick_copies_the_commit_on_the_branch() {
    let fixture = fixture();
    let picked = fixture.id("side");
    let action = GitAction::CherryPick {
        commits: vec![picked],
        mainline: None,
    };
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.subject(), "Side file");
    assert!(fixture.demo.join("side.txt").exists());
    assert_eq!(fixture.operation(), None);
}

#[test]
fn a_conflicting_cherry_pick_leaves_the_files_to_resolve() {
    let fixture = fixture();
    let action = GitAction::CherryPick {
        commits: vec![fixture.id("side~1")],
        mainline: None,
    };
    let failure = fixture.user.run(&action).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    assert_eq!(fixture.operation().unwrap().kind, OperationKind::CherryPick);
}

#[test]
fn a_merge_commit_is_picked_against_the_parent_chosen() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "merged", "side~2"]);
    write_commit(&fixture.demo, "merged.txt", "merged\n", "Merged file");
    git(
        &fixture.demo,
        &["merge", "-q", "--no-ff", "-m", "Merge it", "side"],
    );
    let merge = fixture.id("merged");
    git(&fixture.demo, &["switch", "-q", "main"]);
    let action = GitAction::CherryPick {
        commits: vec![merge.clone()],
        mainline: Some(2),
    };
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.subject(), "Merge it");
    // Against `side`: what the merge brought is the merged file.
    assert!(fixture.demo.join("merged.txt").exists());
    assert!(!fixture.demo.join("side.txt").exists());
}

#[test]
fn a_commit_that_is_not_an_id_never_reaches_git() {
    let fixture = fixture();
    let action = GitAction::CherryPick {
        commits: vec![CommitId::new("--abort")],
        mainline: None,
    };
    let failure = fixture.user.run(&action).unwrap_err();
    assert!(failure.problem.is_some());
}

#[test]
fn a_revert_undoes_the_commit_with_a_new_one() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "side"]);
    let action = GitAction::Revert {
        commits: vec![fixture.id("side")],
        mainline: None,
    };
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.subject(), "Revert \"Side file\"");
    assert!(!fixture.demo.join("side.txt").exists());
}

#[test]
fn a_merge_commit_is_reverted_against_its_first_parent() {
    let fixture = fixture();
    git(
        &fixture.demo,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-X",
            "ours",
            "-m",
            "Merge side",
            "side",
        ],
    );
    assert!(fixture.demo.join("side.txt").exists());
    let action = GitAction::Revert {
        commits: vec![fixture.id("HEAD")],
        mainline: Some(1),
    };
    fixture.user.run(&action).unwrap();
    assert!(!fixture.demo.join("side.txt").exists());
    assert_eq!(fixture.subject(), "Revert \"Merge side\"");
}

#[test]
fn a_conflicting_revert_leaves_the_files_to_resolve() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "side"]);
    write_commit(&fixture.demo, "README.md", "later\n", "Later readme");
    let action = GitAction::Revert {
        commits: vec![fixture.id("HEAD~2")],
        mainline: None,
    };
    let failure = fixture.user.run(&action).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(fixture.operation().unwrap().kind, OperationKind::Revert);
}

fn merge(fixture: &Fixture, rev: &str, mode: MergeMode, message: &str) -> GitAction {
    GitAction::Merge {
        commit: fixture.id(rev),
        mode,
        message: message.into(),
    }
}

#[test]
fn a_merge_that_can_move_forward_does() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "behind", "main~1"]);
    let action = merge(&fixture, "main", MergeMode::Auto, "Merge main");
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.id("behind"), fixture.id("main"));
}

#[test]
fn moving_forward_needs_no_message() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "behind", "main~1"]);
    let action = merge(&fixture, "main", MergeMode::FastForwardOnly, "");
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.id("behind"), fixture.id("main"));
    assert_eq!(git(&fixture.demo, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn a_merge_commit_is_made_when_asked_or_needed() {
    for mode in [MergeMode::Auto, MergeMode::NoFastForward] {
        let fixture = fixture();
        git(&fixture.demo, &["switch", "-q", "-c", "other", "main~1"]);
        write_commit(&fixture.demo, "other.txt", "other\n", "Other file");
        let action = merge(&fixture, "side", mode, "Merge side into other");
        fixture.user.run(&action).unwrap();
        assert_eq!(fixture.subject(), "Merge side into other");
        let parents = git(&fixture.demo, &["log", "-1", "--format=%P"]);
        assert_eq!(parents.split(' ').count(), 2);
    }
}

#[test]
fn fast_forward_only_refuses_diverged_branches() {
    let fixture = fixture();
    let before = fixture.id("main");
    let action = merge(&fixture, "side", MergeMode::FastForwardOnly, "Merge side");
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::CannotFastForward));
    assert_eq!(fixture.id("main"), before);
}

#[test]
fn a_message_like_an_option_stays_a_message() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "other", "main~1"]);
    write_commit(&fixture.demo, "other.txt", "other\n", "Other file");
    let action = merge(&fixture, "side", MergeMode::NoFastForward, "--abort");
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.subject(), "--abort");
}

#[test]
fn a_conflicting_merge_waits_for_the_files() {
    let fixture = fixture();
    let action = merge(&fixture, "side", MergeMode::Auto, "Merge side");
    let failure = fixture.user.run(&action).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    assert_eq!(fixture.operation().unwrap().kind, OperationKind::Merge);
    fixture
        .user
        .run(&GitAction::Abort(OperationKind::Merge))
        .unwrap();
    assert!(fixture.clean());
}

fn undo(fixture: &Fixture, branch: &str, from: &str, to: &str) -> GitAction {
    GitAction::UndoTo {
        branch: branch.into(),
        from: fixture.id(from),
        to: fixture.id(to),
    }
}

#[test]
fn undoing_brings_the_branch_back_and_keeps_the_changes() {
    let fixture = fixture();
    let before = fixture.id("main");
    let pick = GitAction::CherryPick {
        commits: vec![fixture.id("side")],
        mainline: None,
    };
    fixture.user.run(&pick).unwrap();
    std::fs::write(fixture.demo.join("other.txt"), "kept\n").unwrap();
    let action = undo(&fixture, "main", "main", "main~1");
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.id("main"), before);
    assert!(!fixture.demo.join("side.txt").exists());
    assert!(fixture.demo.join("other.txt").exists());
}

#[test]
fn undoing_is_refused_once_the_branch_has_moved() {
    let fixture = fixture();
    let action = undo(&fixture, "main", "main~1", "main~1");
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::HeadMoved));
    let other = undo(&fixture, "side", "main", "main~1");
    let failure = fixture.user.run(&other).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::HeadMoved));
}

#[test]
fn undoing_never_loses_a_change_in_progress() {
    let fixture = fixture();
    let before = fixture.id("main");
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    let action = undo(&fixture, "main", "main", "main~1");
    fixture.user.run(&action).unwrap_err();
    assert_eq!(fixture.id("main"), before);
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
}

#[test]
fn another_branch_is_put_back_while_it_has_not_moved() {
    let fixture = fixture();
    let before = fixture.id("side~1");
    let back = GitAction::MoveBranch {
        branch: "side".into(),
        from: fixture.id("side"),
        to: before.clone(),
    };
    fixture.user.run(&back).unwrap();
    assert_eq!(fixture.id("side"), before);
    let failure = fixture.user.run(&back).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::HeadMoved));
}

/// `main` and `apart`, which change different files.
fn apart() -> Fixture {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "apart", "main~1"]);
    write_commit(&fixture.demo, "one.txt", "one\n", "One");
    write_commit(&fixture.demo, "two.txt", "two\n", "Two");
    git(&fixture.demo, &["switch", "-q", "main"]);
    fixture
}

const CHOSEN: &str = "All of it\n\n- One\n#12 is kept";

fn message(fixture: &Fixture) -> String {
    git(&fixture.demo, &["log", "-1", "--format=%B"])
        .trim()
        .to_owned()
}

fn problem(fixture: &Fixture, action: &GitAction) -> GitProblem {
    fixture.user.run(action).unwrap_err().problem.unwrap()
}

#[test]
fn a_squash_makes_a_single_commit() {
    let fixture = apart();
    // Git refuses this setting next to a squash.
    git(&fixture.demo, &["config", "merge.ff", "false"]);
    let before = fixture.id("main");
    let action = merge(&fixture, "apart", MergeMode::Squash, CHOSEN);
    fixture.user.run(&action).unwrap();
    assert_eq!(message(&fixture), CHOSEN);
    assert_eq!(fixture.id("main~1"), before);
    assert_eq!(
        git(&fixture.demo, &["log", "-1", "--format=%P"]),
        before.as_str()
    );
    assert!(fixture.demo.join("one.txt").exists());
    assert!(fixture.operation().is_none());
    assert!(fixture.clean());
}

#[test]
fn a_squash_refuses_staged_files_and_leaves_them() {
    let fixture = apart();
    std::fs::write(fixture.demo.join("mine.txt"), "mine\n").unwrap();
    git(&fixture.demo, &["add", "mine.txt"]);
    let action = merge(&fixture, "apart", MergeMode::Squash, CHOSEN);
    assert_eq!(problem(&fixture, &action), GitProblem::StagedChanges);
    assert!(!fixture.demo.join("one.txt").exists());
    assert!(fixture.operation().is_none());
}

#[test]
fn a_squash_that_brings_nothing_says_so() {
    let fixture = apart();
    let action = merge(&fixture, "apart", MergeMode::Squash, CHOSEN);
    fixture.user.run(&action).unwrap();
    let made = fixture.id("main");
    assert_eq!(problem(&fixture, &action), GitProblem::NothingToMerge);
    assert_eq!(fixture.id("main"), made);
    assert!(!fixture.demo.join(".git/SQUASH_MSG").exists());
}

#[test]
fn a_conflicting_squash_waits_then_keeps_its_message() {
    let fixture = fixture();
    let action = merge(&fixture, "side", MergeMode::Squash, CHOSEN);
    let failure = fixture.user.run(&action).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    let operation = fixture.operation().unwrap();
    assert_eq!(operation.kind, OperationKind::Squash);
    assert_eq!(operation.commit, Some(fixture.id("side")));
    let repo = GixRepository::open(&fixture.demo).unwrap();
    let conflict = repo.conflict("README.md").unwrap();
    assert_eq!(conflict.right.name, "side");
    std::fs::write(fixture.demo.join("README.md"), "both\n").unwrap();
    git(&fixture.demo, &["add", "README.md"]);
    assert_eq!(fixture.operation().unwrap().kind, OperationKind::Squash);
    let go_on = GitAction::Continue(OperationKind::Squash);
    fixture.user.run(&go_on).unwrap();
    assert_eq!(message(&fixture), CHOSEN);
    assert!(fixture.operation().is_none());
    assert!(fixture.clean());
}

#[test]
fn an_aborted_squash_leaves_everything_as_it_was() {
    let fixture = fixture();
    let before = fixture.id("main");
    std::fs::write(fixture.demo.join("mine.txt"), "mine\n").unwrap();
    let action = merge(&fixture, "side", MergeMode::Squash, CHOSEN);
    fixture.user.run(&action).unwrap_err();
    let abort = GitAction::Abort(OperationKind::Squash);
    fixture.user.run(&abort).unwrap();
    assert_eq!(fixture.id("main"), before);
    assert!(fixture.operation().is_none());
    assert_eq!(
        git(&fixture.demo, &["status", "--porcelain"]),
        "?? mine.txt"
    );
    let left = std::fs::read_dir(fixture.demo.join(".git")).unwrap();
    let left = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    assert_eq!(left.filter(|name| name.contains("SQUASH")).count(), 0);
}

#[test]
fn a_squash_started_elsewhere_is_ended_with_the_message_of_git() {
    let fixture = apart();
    git(&fixture.demo, &["merge", "-q", "--squash", "apart"]);
    assert_eq!(fixture.operation().unwrap().kind, OperationKind::Squash);
    let go_on = GitAction::Continue(OperationKind::Squash);
    fixture.user.run(&go_on).unwrap();
    assert_eq!(fixture.subject(), "Squashed commit of the following:");
}
