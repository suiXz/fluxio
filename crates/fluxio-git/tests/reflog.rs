mod common;

use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_core::{CommitId, ReflogAction, ReflogEntry, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::reset::ResetMode;

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    user: Git,
}

/// The demo with no change left, on `main`.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    git(&demo, &["stash", "--include-untracked"]);
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: demo.clone(),
    };
    Fixture { dir, demo, user }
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

    fn reflog(&self, name: &str) -> Option<Vec<ReflogEntry>> {
        GixRepository::open(&self.demo)
            .unwrap()
            .reflog(name)
            .unwrap()
    }

    fn names(&self) -> Vec<String> {
        GixRepository::open(&self.demo)
            .unwrap()
            .reflog_names()
            .unwrap()
    }
}

#[test]
fn head_lists_commits_amends_and_checkouts_newest_first() {
    let fixture = fixture();
    let before = fixture.id("HEAD");
    write_commit(&fixture.demo, "a.txt", "a\n", "Add a, wip");
    let wip = fixture.id("HEAD");
    git(&fixture.demo, &["commit", "-q", "--amend", "-m", "Add a"]);
    git(&fixture.demo, &["switch", "-q", "feature/report"]);
    let entries = fixture.reflog("HEAD").unwrap();
    assert_eq!(entries[0].selector, "HEAD@{0}");
    assert_eq!(
        entries[0].action,
        ReflogAction::Checkout {
            from: "main".into(),
            to: "feature/report".into()
        }
    );
    assert_eq!(entries[0].new, fixture.id("feature/report"));
    assert_eq!(entries[1].selector, "HEAD@{1}");
    assert_eq!(entries[1].action, ReflogAction::Amend);
    assert_eq!(entries[1].text, "Add a");
    assert_eq!(entries[1].old.as_ref(), Some(&wip));
    assert_eq!(entries[2].action, ReflogAction::Commit);
    assert_eq!(entries[2].text, "Add a, wip");
    assert_eq!(entries[2].old.as_ref(), Some(&before));
    assert_eq!(entries[2].message, "commit: Add a, wip");
    assert!(entries[0].time.seconds >= entries[2].time.seconds);
}

#[test]
fn a_branch_has_its_own_reflog_and_loses_it_when_deleted() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "tmp"]);
    write_commit(&fixture.demo, "t.txt", "t\n", "On tmp");
    let lost = fixture.id("HEAD");
    git(&fixture.demo, &["switch", "-q", "main"]);
    let tmp = fixture.reflog("tmp").unwrap();
    assert_eq!(tmp[0].selector, "tmp@{0}");
    assert_eq!(tmp[0].action, ReflogAction::Commit);
    assert_eq!(tmp[1].action, ReflogAction::Branch);
    assert!(fixture.names().contains(&"tmp".to_owned()));
    git(&fixture.demo, &["branch", "-q", "-D", "tmp"]);
    assert_eq!(fixture.reflog("tmp"), None);
    assert!(!fixture.names().contains(&"tmp".to_owned()));
    // HEAD still knows the commit made there.
    let head = fixture.reflog("HEAD").unwrap();
    assert!(head.iter().any(|entry| entry.new == lost));
}

#[test]
fn a_rebase_and_a_reset_are_read() {
    let fixture = fixture();
    git(&fixture.demo, &["switch", "-q", "-c", "rebased"]);
    write_commit(&fixture.demo, "r.txt", "r\n", "On rebased");
    git(&fixture.demo, &["switch", "-q", "main"]);
    write_commit(&fixture.demo, "m.txt", "m\n", "On main");
    git(&fixture.demo, &["rebase", "-q", "main", "rebased"]);
    git(&fixture.demo, &["reset", "-q", "--keep", "HEAD~1"]);
    let entries = fixture.reflog("HEAD").unwrap();
    assert_eq!(
        entries[0].action,
        ReflogAction::Reset {
            to: "HEAD~1".into()
        }
    );
    let steps: Vec<_> = entries[1..4]
        .iter()
        .map(|entry| match &entry.action {
            ReflogAction::Rebase { step, pull: false } => step.as_str(),
            other => panic!("not a rebase step: {other:?}"),
        })
        .collect();
    assert_eq!(steps, ["finish", "pick", "start"]);
    let rebased = fixture.reflog("rebased").unwrap();
    assert!(matches!(&rebased[0].action, ReflogAction::Reset { .. }));
    assert!(matches!(&rebased[1].action, ReflogAction::Rebase { step, .. } if step == "finish"));
}

#[test]
fn names_start_with_head_then_local_then_remote_branches() {
    let fixture = fixture();
    let remote = fixture.dir.path().join("remote.git");
    git(
        &fixture.demo,
        &["clone", "-q", "--bare", ".", remote.to_str().unwrap()],
    );
    git(
        &fixture.demo,
        &["remote", "add", "backup", remote.to_str().unwrap()],
    );
    git(&fixture.demo, &["fetch", "-q", "backup"]);
    git(&fixture.demo, &["remote", "set-head", "backup", "main"]);
    let names = fixture.names();
    let locals = [
        "feature/export",
        "feature/login",
        "feature/report",
        "gh-pages",
        "main",
        "topic/a",
        "topic/b",
        "topic/c",
    ];
    assert_eq!(names[0], "HEAD");
    assert_eq!(names[1..=locals.len()], locals);
    let remotes = &names[locals.len() + 1..];
    assert!(remotes.is_sorted(), "{names:?}");
    assert!(remotes.contains(&"backup/main".to_owned()));
    assert!(!remotes.iter().any(|name| name.ends_with("/HEAD")));
    let entries = fixture.reflog("backup/main").unwrap();
    assert_eq!(entries[0].selector, "backup/main@{0}");
    assert_eq!(entries[0].new, fixture.id("backup/main"));
    assert_eq!(fixture.reflog("nothing-here"), None);
}

#[test]
fn a_linked_worktree_has_its_own_head_reflog() {
    let fixture = fixture();
    let other = fixture.dir.path().join("other");
    git(
        &fixture.demo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            other.to_str().unwrap(),
            "HEAD~1",
        ],
    );
    write_commit(&other, "w.txt", "w\n", "In the worktree");
    let repo = GixRepository::open(&other).unwrap();
    let entries = repo.reflog("HEAD").unwrap().unwrap();
    assert_eq!(entries[0].text, "In the worktree");
    let main = fixture.reflog("HEAD").unwrap();
    assert!(main.iter().all(|entry| entry.text != "In the worktree"));
}

#[test]
fn no_reflog_when_git_keeps_none() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["config", "core.logAllRefUpdates", "false"]);
    write_commit(dir.path(), "a.txt", "a\n", "First");
    let repo = GixRepository::open(dir.path()).unwrap();
    assert_eq!(repo.reflog("HEAD").unwrap(), None);
    assert_eq!(repo.reflog("main").unwrap(), None);
    assert!(repo.reflog_names().unwrap().is_empty());
}

fn reset(fixture: &Fixture, from: &str, to: &str) -> GitAction {
    GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id(from),
        to: fixture.id(to),
        mode: ResetMode::Keep,
        replaced: Vec::new(),
    }
}

#[test]
fn resetting_moves_the_branch_and_keeps_the_changes() {
    let fixture = fixture();
    let target = fixture.id("main");
    write_commit(&fixture.demo, "gone.txt", "g\n", "Leaves the branch");
    std::fs::write(fixture.demo.join("kept.txt"), "kept\n").unwrap();
    let action = GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id("main"),
        to: target.clone(),
        mode: ResetMode::Keep,
        replaced: Vec::new(),
    };
    fixture.user.run(&action).unwrap();
    assert_eq!(fixture.id("main"), target);
    assert!(!fixture.demo.join("gone.txt").exists());
    assert!(fixture.demo.join("kept.txt").exists());
    let entries = fixture.reflog("HEAD").unwrap();
    assert!(matches!(entries[0].action, ReflogAction::Reset { .. }));
}

#[test]
fn resetting_is_refused_once_the_branch_has_moved() {
    let fixture = fixture();
    let action = reset(&fixture, "main~1", "main~1");
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::HeadMoved));
    git(&fixture.demo, &["switch", "-q", "feature/report"]);
    let action = reset(&fixture, "main", "main~1");
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::HeadMoved));
}

#[test]
fn resetting_is_refused_by_git_when_a_change_would_be_lost() {
    let fixture = fixture();
    let target = fixture.id("main");
    write_commit(&fixture.demo, "both.txt", "committed\n", "Adds both");
    std::fs::write(fixture.demo.join("both.txt"), "changed\n").unwrap();
    let action = GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id("main"),
        to: target,
        mode: ResetMode::Keep,
        replaced: Vec::new(),
    };
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, None);
    assert!(failure.message.contains("both.txt"), "{}", failure.message);
    assert_eq!(
        std::fs::read_to_string(fixture.demo.join("both.txt")).unwrap(),
        "changed\n"
    );
}
