mod common;

use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_core::{CommitId, RepositoryReader, Worktree, WorktreeHead};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem, WorktreeTarget};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    dir: tempfile::TempDir,
    demo: PathBuf,
    user: Git,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: demo.clone(),
    };
    Fixture { dir, demo, user }
}

impl Fixture {
    /// A folder next to the demo repository, which does not exist yet.
    fn beside(&self, name: &str) -> PathBuf {
        fluxio_testkit::real_path(self.dir.path()).join(name)
    }

    fn worktrees(&self) -> Vec<Worktree> {
        GixRepository::open(&self.demo)
            .unwrap()
            .worktrees()
            .unwrap()
    }

    fn add(&self, path: &Path, target: WorktreeTarget) {
        let action = GitAction::AddWorktree {
            path: path.to_path_buf(),
            target,
        };
        self.user.run(&action).unwrap();
    }

    fn head(&self) -> CommitId {
        CommitId::new(git(&self.demo, &["rev-parse", "HEAD"]))
    }
}

fn problem(result: Result<(), fluxio_git::actions::GitFailure>) -> GitProblem {
    result.unwrap_err().problem.expect("refused by Fluxio")
}

fn branch(name: &str) -> WorktreeHead {
    WorktreeHead::Branch(name.into())
}

#[test]
fn a_repository_alone_has_its_main_worktree() {
    let f = fixture();
    let list = f.worktrees();
    assert_eq!(list.len(), 1);
    assert!(list[0].main);
    assert_eq!(list[0].path, fluxio_testkit::real_path(&f.demo));
    assert_eq!(list[0].head, branch("main"));
    assert_eq!(list[0].lock, None);
    assert!(!list[0].missing);
}

#[test]
fn lists_linked_worktrees_after_the_main_one_by_path() {
    let f = fixture();
    let login = f.beside("demo-login");
    let detached = f.beside("demo-a-detached");
    f.add(&login, WorktreeTarget::Branch("feature/login".into()));
    f.add(&detached, WorktreeTarget::Detached(f.head()));
    let list = f.worktrees();
    let paths: Vec<_> = list.iter().map(|w| w.path.clone()).collect();
    assert_eq!(paths, [fluxio_testkit::real_path(&f.demo), detached, login]);
    assert_eq!(list[1].head, WorktreeHead::Detached(f.head()));
    assert_eq!(list[2].head, branch("feature/login"));
    assert!(!list[1].main && !list[2].main);
}

#[test]
fn reads_the_lock_and_its_reason() {
    let f = fixture();
    let with_reason = f.beside("demo-disk");
    let without = f.beside("demo-plain");
    f.add(&with_reason, WorktreeTarget::Branch("topic/a".into()));
    f.add(&without, WorktreeTarget::Branch("topic/b".into()));
    let path = with_reason.to_str().unwrap();
    git(
        &f.demo,
        &["worktree", "lock", "--reason", "external disk", path],
    );
    git(&f.demo, &["worktree", "lock", without.to_str().unwrap()]);
    let list = f.worktrees();
    assert_eq!(list[1].lock.as_deref(), Some("external disk"));
    assert_eq!(list[2].lock.as_deref(), Some(""));
}

#[test]
fn a_worktree_whose_folder_is_gone_is_missing() {
    let f = fixture();
    let gone = f.beside("demo-gone");
    f.add(&gone, WorktreeTarget::Branch("topic/a".into()));
    std::fs::remove_dir_all(&gone).unwrap();
    let list = f.worktrees();
    assert_eq!(list.len(), 2);
    assert!(list[1].missing);
    // As this system writes it: two paths with other separators would be equal.
    assert_eq!(list[1].path.to_str(), gone.to_str());
    assert_eq!(list[1].head, branch("topic/a"));
}

#[test]
fn a_linked_worktree_lists_them_all_too() {
    let f = fixture();
    let login = f.beside("demo-login");
    f.add(&login, WorktreeTarget::Branch("feature/login".into()));
    let seen_from_linked = GixRepository::open(&login).unwrap().worktrees().unwrap();
    assert_eq!(seen_from_linked, f.worktrees());
}

#[test]
fn a_bare_repository_has_no_main_worktree() {
    let f = fixture();
    let bare = f.demo.parent().unwrap().join("origin.git");
    let linked = f.beside("origin-main");
    git(
        &bare,
        &["worktree", "add", "-q", linked.to_str().unwrap(), "main"],
    );
    let list = GixRepository::open(&bare).unwrap().worktrees().unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].main);
    assert_eq!(list[0].path, linked);
}

#[test]
fn adds_a_worktree_with_a_new_branch() {
    let f = fixture();
    let path = f.beside("demo-fix login é");
    let target = WorktreeTarget::NewBranch {
        name: "fix/login".into(),
        at: f.head(),
    };
    f.add(&path, target);
    assert_eq!(f.worktrees()[1].head, branch("fix/login"));
    assert_eq!(f.worktrees()[1].path, path);
    assert!(path.join("README.md").exists());
}

#[test]
fn adds_a_worktree_that_follows_a_remote_branch() {
    let f = fixture();
    let path = f.beside("demo-review");
    let target = WorktreeTarget::Track {
        name: "review".into(),
        remote_ref: "origin/feature/export".into(),
    };
    f.add(&path, target);
    let upstream = git(&path, &["rev-parse", "--abbrev-ref", "review@{upstream}"]);
    assert_eq!(upstream, "origin/feature/export");
}

#[test]
fn refuses_a_branch_checked_out_elsewhere() {
    let f = fixture();
    let action = GitAction::AddWorktree {
        path: f.beside("demo-main"),
        target: WorktreeTarget::Branch("main".into()),
    };
    let expected = GitProblem::BranchInOtherWorktree(fluxio_testkit::real_path(&f.demo));
    assert_eq!(problem(f.user.run(&action)), expected);
}

#[test]
fn refuses_a_folder_that_holds_files_but_takes_an_empty_one() {
    let f = fixture();
    let full = f.beside("full");
    std::fs::create_dir(&full).unwrap();
    std::fs::write(full.join("notes.txt"), "keep").unwrap();
    let action = |path: &Path| GitAction::AddWorktree {
        path: path.to_path_buf(),
        target: WorktreeTarget::Branch("topic/a".into()),
    };
    assert_eq!(
        problem(f.user.run(&action(&full))),
        GitProblem::FolderNotEmpty(full.clone())
    );
    let empty = f.beside("empty");
    std::fs::create_dir(&empty).unwrap();
    f.user.run(&action(&empty)).unwrap();
}

#[test]
fn refuses_a_relative_folder_and_an_option_like_name() {
    let f = fixture();
    let relative = GitAction::AddWorktree {
        path: PathBuf::from("../elsewhere"),
        target: WorktreeTarget::Branch("topic/a".into()),
    };
    assert!(matches!(
        problem(f.user.run(&relative)),
        GitProblem::RelativePath(_)
    ));
    let option = GitAction::AddWorktree {
        path: f.beside("demo-x"),
        target: WorktreeTarget::Branch("--force".into()),
    };
    assert!(matches!(
        problem(f.user.run(&option)),
        GitProblem::InvalidName(_)
    ));
}

#[test]
fn removes_a_clean_worktree_and_keeps_its_branch() {
    let f = fixture();
    let path = f.beside("demo-topic");
    f.add(&path, WorktreeTarget::Branch("topic/a".into()));
    let remove = GitAction::RemoveWorktree {
        path: path.clone(),
        force: false,
        locked: false,
    };
    f.user.run(&remove).unwrap();
    assert!(!path.exists());
    assert_eq!(f.worktrees().len(), 1);
    git(&f.demo, &["rev-parse", "--verify", "topic/a"]);
}

#[test]
fn a_changed_worktree_is_removed_only_when_forced() {
    let f = fixture();
    let path = f.beside("demo-topic");
    f.add(&path, WorktreeTarget::Branch("topic/a".into()));
    std::fs::write(path.join("new.txt"), "draft").unwrap();
    let remove = |force| GitAction::RemoveWorktree {
        path: path.clone(),
        force,
        locked: false,
    };
    assert_eq!(
        problem(f.user.run(&remove(false))),
        GitProblem::WorktreeDirty
    );
    assert!(path.join("new.txt").exists());
    f.user.run(&remove(true)).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_locked_worktree_is_removed_only_when_its_lock_is_lifted() {
    let f = fixture();
    let path = f.beside("demo-disk");
    f.add(&path, WorktreeTarget::Branch("topic/a".into()));
    git(
        &f.demo,
        &[
            "worktree",
            "lock",
            "--reason",
            "external disk",
            path.to_str().unwrap(),
        ],
    );
    let remove = |locked| GitAction::RemoveWorktree {
        path: path.clone(),
        force: false,
        locked,
    };
    let expected = GitProblem::WorktreeLocked("external disk".into());
    assert_eq!(problem(f.user.run(&remove(false))), expected);
    f.user.run(&remove(true)).unwrap();
    assert!(!path.exists());
}

#[test]
fn refuses_to_remove_a_folder_that_is_no_worktree() {
    let f = fixture();
    let remove = GitAction::RemoveWorktree {
        path: f.beside("nothing"),
        force: true,
        locked: false,
    };
    assert!(matches!(
        problem(f.user.run(&remove)),
        GitProblem::NoSuchWorktree(_)
    ));
}

#[test]
fn prune_forgets_the_worktrees_whose_folder_is_gone() {
    let f = fixture();
    let gone = f.beside("demo-gone");
    let kept = f.beside("demo-kept");
    f.add(&gone, WorktreeTarget::Branch("topic/a".into()));
    f.add(&kept, WorktreeTarget::Branch("topic/b".into()));
    std::fs::remove_dir_all(&gone).unwrap();
    f.user.run(&GitAction::PruneWorktrees).unwrap();
    let paths: Vec<_> = f.worktrees().into_iter().map(|w| w.path).collect();
    assert_eq!(paths, [fluxio_testkit::real_path(&f.demo), kept]);
}

#[test]
fn counts_the_changes_of_another_worktree() {
    let f = fixture();
    let path = f.beside("demo-topic");
    f.add(&path, WorktreeTarget::Branch("topic/a".into()));
    std::fs::write(path.join("new.txt"), "draft").unwrap();
    std::fs::write(path.join("README.md"), "changed").unwrap();
    let changes = GixRepository::open(&path)
        .unwrap()
        .working_changes()
        .unwrap();
    assert_eq!(changes.staged.len() + changes.unstaged.len(), 2);
}

#[test]
fn a_worktree_is_locked_and_unlocked() {
    let f = fixture();
    let path = f.beside("demo-disk");
    f.add(&path, WorktreeTarget::Branch("topic/a".into()));
    let lock = |reason: &str| GitAction::LockWorktree {
        path: path.clone(),
        reason: reason.into(),
    };
    let unlock = GitAction::UnlockWorktree { path: path.clone() };
    let locked = || f.worktrees().iter().find_map(|w| w.lock.clone());

    f.user.run(&lock("--force of habit")).unwrap();
    assert_eq!(locked().as_deref(), Some("--force of habit"));
    f.user.run(&unlock).unwrap();
    assert_eq!(locked(), None);
    f.user.run(&lock("")).unwrap();
    assert_eq!(locked().as_deref(), Some(""));

    let gone = GitAction::UnlockWorktree {
        path: f.beside("nothing"),
    };
    assert!(matches!(
        problem(f.user.run(&gone)),
        GitProblem::NoSuchWorktree(_)
    ));
}
