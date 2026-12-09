mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::{git, make_demo};
use fluxio_core::{PushTarget, RepositoryReader, Tracking};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    origin: PathBuf,
    user: Git,
}

/// The demo repository, whose `main` follows `origin/main` and has the same commits.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["push", "-q", "--set-upstream", "origin", "main"]);
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: demo.clone(),
    };
    Fixture {
        origin: demo.parent().unwrap().join("origin.git"),
        _dir: dir,
        demo,
        user,
    }
}

fn commit(root: &Path, message: &str) {
    git(root, &["commit", "-q", "--allow-empty", "-m", message]);
}

fn last(root: &Path, branch: &str) -> String {
    git(root, &["log", "-1", "--format=%s", branch])
}

impl Fixture {
    /// Pushes a commit to `main` as somebody else.
    fn push_elsewhere(&self, message: &str) {
        let other = self.demo.parent().unwrap().join("other");
        if !other.exists() {
            let parent = self.demo.parent().unwrap();
            git(parent, &["clone", "-q", "origin.git", "other"]);
        }
        commit(&other, message);
        git(&other, &["push", "-q", "origin", "main"]);
    }

    fn tracking(&self, branch: &str) -> Tracking {
        let reader = GixRepository::open(&self.demo).unwrap();
        let all = reader.tracking().unwrap();
        all.into_iter().find(|t| t.branch == branch).unwrap()
    }

    fn push_of(&self, branch: &str) -> GitAction {
        let target = self.tracking(branch).push.unwrap();
        GitAction::Push {
            branch: branch.into(),
            target,
        }
    }
}

fn pull() -> GitAction {
    GitAction::Pull {
        branch: "main".into(),
        remote: "origin".into(),
        upstream: "refs/remotes/origin/main".into(),
    }
}

fn target(remote: &str, branch: &str, follow: bool) -> Option<PushTarget> {
    Some(PushTarget {
        remote: remote.into(),
        branch: branch.into(),
        follow,
    })
}

#[test]
fn a_branch_is_pushed_where_it_comes_from() {
    let fixture = fixture();
    let main = fixture.tracking("main");
    let upstream = main.upstream.unwrap();
    assert_eq!(upstream.name, "origin/main");
    assert_eq!(upstream.full_name, "refs/remotes/origin/main");
    assert_eq!(upstream.remote, "origin");
    assert_eq!(main.push, target("origin", "main", false));

    let new = fixture.tracking("gh-pages");
    assert_eq!(new.upstream, None);
    assert_eq!(new.push, target("origin", "gh-pages", true));
}

#[test]
fn a_branch_started_from_another_one_is_not_pushed_to_it() {
    let fixture = fixture();
    git(
        &fixture.demo,
        &["branch", "--track", "feature/new", "origin/main"],
    );
    let new = fixture.tracking("feature/new");
    assert_eq!(new.upstream.unwrap().name, "origin/main");
    assert_eq!(new.push, target("origin", "feature/new", true));
    // Unless the user asked git for it.
    git(&fixture.demo, &["config", "push.default", "upstream"]);
    let new = fixture.tracking("feature/new");
    assert_eq!(new.push, target("origin", "main", false));
}

#[test]
fn the_remote_to_push_to_may_be_another_one() {
    let fixture = fixture();
    git(&fixture.demo, &["remote", "add", "fork", "../fork.git"]);
    git(&fixture.demo, &["config", "remote.pushDefault", "fork"]);
    let main = fixture.tracking("main");
    assert_eq!(main.upstream.unwrap().name, "origin/main");
    assert_eq!(main.push, target("fork", "main", false));
    let config = ["config", "branch.main.pushRemote", "origin"];
    git(&fixture.demo, &config);
    assert_eq!(
        fixture.tracking("main").push,
        target("origin", "main", false)
    );
}

#[test]
fn without_a_remote_there_is_nowhere_to_push() {
    let fixture = fixture();
    git(&fixture.demo, &["remote", "remove", "origin"]);
    let main = fixture.tracking("main");
    assert_eq!((main.upstream, main.push), (None, None));
}

#[test]
fn what_git_changes_in_the_settings_is_read_again() {
    let fixture = fixture();
    let reader = GixRepository::open(&fixture.demo).unwrap();
    let follows = |reader: &GixRepository| {
        let all = reader.tracking().unwrap();
        let pages = all.into_iter().find(|t| t.branch == "gh-pages").unwrap();
        pages.upstream.map(|upstream| upstream.name)
    };
    assert_eq!(follows(&reader), None);
    fixture.user.run(&fixture.push_of("gh-pages")).unwrap();
    assert_eq!(follows(&reader).as_deref(), Some("origin/gh-pages"));
    assert_eq!(last(&fixture.origin, "gh-pages"), "Publish docs");
}

#[test]
fn a_linked_work_tree_has_the_same_branches() {
    let fixture = fixture();
    let linked = fixture.demo.parent().unwrap().join("linked");
    let args = [
        "worktree",
        "add",
        "-q",
        linked.to_str().unwrap(),
        "gh-pages",
    ];
    git(&fixture.demo, &args);
    let reader = GixRepository::open(&linked).unwrap();
    let all = reader.tracking().unwrap();
    let main = all.into_iter().find(|t| t.branch == "main").unwrap();
    assert_eq!(main.upstream.unwrap().name, "origin/main");
}

#[test]
fn a_pull_moves_the_branch_forward() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    fixture.user.run(&pull()).unwrap();
    assert_eq!(last(&fixture.demo, "main"), "From elsewhere");
    fixture.user.run(&pull()).unwrap();
}

#[test]
fn a_pull_is_fast_forward_whatever_the_settings() {
    let fixture = fixture();
    git(&fixture.demo, &["config", "pull.rebase", "true"]);
    git(&fixture.demo, &["config", "merge.ff", "false"]);
    fixture.push_elsewhere("From elsewhere");
    fixture.user.run(&pull()).unwrap();
    assert_eq!(last(&fixture.demo, "main"), "From elsewhere");
}

#[test]
fn a_pull_changes_nothing_once_the_branches_have_diverged() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    let failure = fixture.user.run(&pull()).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::Diverged));
    assert_eq!(last(&fixture.demo, "main"), "Mine");
}

#[test]
fn a_pull_names_the_files_in_its_way() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    let other = fixture.demo.parent().unwrap().join("other");
    std::fs::write(other.join("README.md"), "theirs\n").unwrap();
    git(&other, &["commit", "-q", "-am", "Change README"]);
    git(&other, &["push", "-q", "origin", "main"]);
    std::fs::write(fixture.demo.join("README.md"), "mine\n").unwrap();
    let failure = fixture.user.run(&pull()).unwrap_err();
    assert_eq!(failure.files, ["README.md"], "{}", failure.message);
    let kept = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(kept, "mine\n");
}

#[test]
fn a_pull_leaves_another_branch_alone() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    git(&fixture.demo, &["switch", "-q", "gh-pages"]);
    let failure = fixture.user.run(&pull()).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::OtherBranch));
    assert_eq!(last(&fixture.demo, "gh-pages"), "Publish docs");
}

#[test]
fn a_pull_says_when_the_remote_branch_is_gone() {
    let fixture = fixture();
    let action = GitAction::Pull {
        branch: "main".into(),
        remote: "origin".into(),
        upstream: "refs/remotes/origin/never".into(),
    };
    let failure = fixture.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::UpstreamGone));
}

#[test]
fn a_stopped_pull_changes_nothing() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    let before = last(&fixture.demo, "main");
    let stopped = fixture.user.run_until(&pull(), &AtomicBool::new(true));
    assert!(stopped.is_err());
    assert_eq!(last(&fixture.demo, "main"), before);
}

#[test]
fn a_push_sends_only_its_branch() {
    let fixture = fixture();
    commit(&fixture.demo, "Mine");
    let pages = git(&fixture.origin, &["branch", "--format=%(refname:short)"]);
    fixture.user.run(&fixture.push_of("main")).unwrap();
    assert_eq!(last(&fixture.origin, "main"), "Mine");
    let after = git(&fixture.origin, &["branch", "--format=%(refname:short)"]);
    assert_eq!(after, pages);
}

#[test]
fn a_push_is_refused_when_the_remote_has_other_commits() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    // Before the fetch, then after it: git does not give the same reason.
    for _ in 0..2 {
        let failure = fixture.user.run(&fixture.push_of("main")).unwrap_err();
        assert_eq!(failure.problem, Some(GitProblem::PushRejected));
        assert_eq!(last(&fixture.origin, "main"), "From elsewhere");
        fixture.user.run(&GitAction::Fetch).unwrap();
    }
}

#[test]
fn a_push_refused_by_the_server_says_why() {
    let fixture = fixture();
    let hook = fixture.origin.join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho 'Closed on Fridays' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    commit(&fixture.demo, "Mine");
    let failure = fixture.user.run(&fixture.push_of("main")).unwrap_err();
    assert_eq!(failure.problem, None);
    assert!(failure.message.contains("Closed on Fridays"));
}
