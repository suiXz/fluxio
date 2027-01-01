mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::{git, make_demo};
use fluxio_core::{
    CommitId, Operation, OperationKind, PushTarget, Remote, RepositoryReader, Tracking,
};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem, PullMode, PushReport};
use fluxio_git::local_merges::Accepted;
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
    // Merges and rebases commit, and a test machine may have no name for that.
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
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
    pull_by(PullMode::FastForward)
}

fn pull_by(mode: PullMode) -> GitAction {
    GitAction::Pull {
        branch: "main".into(),
        remote: "origin".into(),
        upstream: "refs/remotes/origin/main".into(),
        mode,
        stash: false,
        accepted: Accepted::default(),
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
    assert_eq!(upstream.branch, "main");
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
    assert_eq!(
        failure.problem,
        Some(GitProblem::Diverged { has_merges: false })
    );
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
        mode: PullMode::Merge,
        stash: false,
        accepted: Accepted::default(),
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
        fixture
            .user
            .run(&GitAction::Fetch { remote: None })
            .unwrap();
    }
}

#[test]
fn a_push_refused_by_the_server_says_why() {
    let fixture = fixture();
    let hook = fixture.origin.join("hooks/pre-receive");
    fluxio_testkit::write_script(&hook, "echo 'Closed on Fridays' >&2; exit 1");
    commit(&fixture.demo, "Mine");
    let failure = fixture.user.run(&fixture.push_of("main")).unwrap_err();
    assert_eq!(failure.problem, None);
    assert!(failure.message.contains("Closed on Fridays"));
}

fn parents(root: &Path) -> usize {
    git(root, &["log", "-1", "--format=%P"]).split(' ').count()
}

fn subjects(root: &Path, count: usize) -> Vec<String> {
    let count = format!("-{count}");
    let log = git(root, &["log", &count, "--format=%s"]);
    log.lines().map(str::to_owned).collect()
}

impl Fixture {
    fn operation(&self) -> Option<Operation> {
        GixRepository::open(&self.demo)
            .unwrap()
            .operation()
            .unwrap()
    }

    /// Both sides change the README: here, and on the server.
    fn diverge_on_readme(&self) {
        let other = self.demo.parent().unwrap().join("other");
        self.push_elsewhere("Prepare");
        std::fs::write(other.join("README.md"), "theirs\n").unwrap();
        git(&other, &["commit", "-q", "-am", "Theirs"]);
        git(&other, &["push", "-q", "origin", "main"]);
        std::fs::write(self.demo.join("README.md"), "mine\n").unwrap();
        git(&self.demo, &["commit", "-q", "-am", "Mine"]);
    }

    fn resolve_readme(&self, text: &str) {
        std::fs::write(self.demo.join("README.md"), text).unwrap();
        let stage = GitAction::Stage {
            paths: vec!["README.md".into()],
        };
        self.user.run(&stage).unwrap();
    }
}

#[test]
fn a_merge_pull_joins_diverged_branches() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    fixture.user.run(&pull_by(PullMode::Merge)).unwrap();
    assert_eq!(parents(&fixture.demo), 2);
    assert_eq!(fixture.operation(), None);
}

#[test]
fn a_merge_pull_only_moves_forward_when_it_can() {
    let fixture = fixture();
    git(&fixture.demo, &["config", "merge.ff", "false"]);
    fixture.push_elsewhere("From elsewhere");
    fixture.user.run(&pull_by(PullMode::Merge)).unwrap();
    assert_eq!(last(&fixture.demo, "main"), "From elsewhere");
    assert_eq!(parents(&fixture.demo), 1);
}

#[test]
fn a_rebase_pull_puts_the_local_commits_on_top() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    fixture.user.run(&pull_by(PullMode::Rebase)).unwrap();
    assert_eq!(subjects(&fixture.demo, 2), ["Mine", "From elsewhere"]);
    assert_eq!(parents(&fixture.demo), 1);
}

#[test]
fn a_rebase_pull_says_when_changed_files_are_in_its_way() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    let failure = fixture.user.run(&pull_by(PullMode::Rebase)).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::LocalChanges));
    assert_eq!(subjects(&fixture.demo, 1), ["Mine"]);
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
}

#[test]
fn a_rebase_pull_can_put_the_changed_files_aside() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    std::fs::write(fixture.demo.join("README.md"), "changed\n").unwrap();
    let stashes = git(&fixture.demo, &["stash", "list"]);
    let mut action = pull_by(PullMode::Rebase);
    if let GitAction::Pull { stash, .. } = &mut action {
        *stash = true;
    }
    fixture.user.run(&action).unwrap();
    assert_eq!(subjects(&fixture.demo, 2), ["Mine", "From elsewhere"]);
    // Brought back once the rebase is done, and not left in the list.
    let readme = std::fs::read_to_string(fixture.demo.join("README.md")).unwrap();
    assert_eq!(readme, "changed\n");
    assert_eq!(git(&fixture.demo, &["stash", "list"]), stashes);
}

#[test]
fn a_rebase_pull_refused_for_another_reason_says_what_git_says() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    let hook = fixture.demo.join(".git/hooks/pre-rebase");
    fluxio_testkit::write_script(&hook, "echo 'Not today' >&2; exit 1");
    let failure = fixture.user.run(&pull_by(PullMode::Rebase)).unwrap_err();
    assert_eq!(failure.problem, None);
    assert!(failure.message.contains("Not today"), "{}", failure.message);
}

#[test]
fn a_pull_with_nothing_new_changes_nothing() {
    let fixture = fixture();
    commit(&fixture.demo, "Mine");
    for mode in [PullMode::Merge, PullMode::Rebase] {
        fixture.user.run(&pull_by(mode)).unwrap();
        assert_eq!(subjects(&fixture.demo, 1), ["Mine"]);
    }
}

#[test]
fn a_conflicting_merge_leaves_the_files_to_resolve() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    let failure = fixture.user.run(&pull_by(PullMode::Merge)).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    let merging = Operation {
        kind: OperationKind::Merge,
        step: None,
        commit: None,
        series: None,
        stopped: None,
        flow: None,
    };
    assert_eq!(fixture.operation(), Some(merging));
}

#[test]
fn a_conflicting_rebase_says_how_far_it_is() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    commit(&fixture.demo, "Mine again");
    let failure = fixture.user.run(&pull_by(PullMode::Rebase)).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    let rebasing = Operation {
        kind: OperationKind::Rebase,
        step: Some((1, 2)),
        commit: None,
        series: None,
        stopped: None,
        flow: None,
    };
    assert_eq!(fixture.operation(), Some(rebasing));
}

#[test]
fn an_abort_brings_the_branch_back() {
    for kind in [OperationKind::Merge, OperationKind::Rebase] {
        let fixture = fixture();
        fixture.diverge_on_readme();
        let mode = match kind {
            OperationKind::Merge => PullMode::Merge,
            _ => PullMode::Rebase,
        };
        fixture.user.run(&pull_by(mode)).unwrap_err();
        fixture.user.run(&GitAction::Abort(kind)).unwrap();
        assert_eq!(fixture.operation(), None);
        assert_eq!(last(&fixture.demo, "main"), "Mine");
        assert_eq!(git(&fixture.demo, &["status", "--porcelain"]), "");
    }
}

#[test]
fn continuing_a_resolved_merge_commits_it() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    fixture.user.run(&pull_by(PullMode::Merge)).unwrap_err();
    fixture.resolve_readme("both\n");
    let merge = GitAction::Continue(OperationKind::Merge);
    fixture.user.run(&merge).unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(parents(&fixture.demo), 2);
    let readme = git(&fixture.demo, &["show", "HEAD:README.md"]);
    assert_eq!(readme, "both");
}

#[test]
fn continuing_a_rebase_goes_to_the_next_conflict() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    std::fs::write(fixture.demo.join("README.md"), "mine again\n").unwrap();
    git(&fixture.demo, &["commit", "-q", "-am", "Mine again"]);
    fixture.user.run(&pull_by(PullMode::Rebase)).unwrap_err();
    fixture.resolve_readme("both\n");
    let rebase = GitAction::Continue(OperationKind::Rebase);
    let failure = fixture.user.run(&rebase).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["README.md"]);
    let step = fixture.operation().unwrap().step;
    assert_eq!(step, Some((2, 2)));
    fixture.resolve_readme("all\n");
    fixture.user.run(&rebase).unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(subjects(&fixture.demo, 3), ["Mine again", "Mine", "Theirs"]);
}

#[test]
fn continuing_with_conflicts_left_changes_nothing() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    fixture.user.run(&pull_by(PullMode::Merge)).unwrap_err();
    let merge = GitAction::Continue(OperationKind::Merge);
    let failure = fixture.user.run(&merge).unwrap_err();
    assert!(!failure.done);
    assert!(fixture.operation().is_some());
}

#[test]
fn skipping_drops_the_commit_in_conflict() {
    let fixture = fixture();
    fixture.diverge_on_readme();
    fixture.user.run(&pull_by(PullMode::Rebase)).unwrap_err();
    fixture
        .user
        .run(&GitAction::SkipCommit(OperationKind::Rebase))
        .unwrap();
    assert_eq!(fixture.operation(), None);
    assert_eq!(subjects(&fixture.demo, 1), ["Theirs"]);
}

impl Fixture {
    fn force_push(&self, expected: Option<&str>) -> GitAction {
        let target = self.tracking("main").push.unwrap();
        GitAction::ForcePush {
            branch: "main".into(),
            target,
            expected: expected.map(fluxio_core::CommitId::new),
        }
    }

    fn seen(&self, name: &str) -> String {
        git(&self.demo, &["rev-parse", name])
    }
}

#[test]
fn a_force_push_replaces_what_was_seen_on_the_remote() {
    let fixture = fixture();
    fixture.push_elsewhere("From elsewhere");
    commit(&fixture.demo, "Mine");
    fixture
        .user
        .run(&GitAction::Fetch { remote: None })
        .unwrap();
    let seen = fixture.seen("origin/main");
    fixture.user.run(&fixture.force_push(Some(&seen))).unwrap();
    assert_eq!(last(&fixture.origin, "main"), "Mine");
}

#[test]
fn a_force_push_is_refused_when_the_remote_moved_since() {
    let fixture = fixture();
    commit(&fixture.demo, "Mine");
    let seen = fixture.seen("origin/main");
    fixture.push_elsewhere("From elsewhere");
    let failure = fixture
        .user
        .run(&fixture.force_push(Some(&seen)))
        .unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::RemoteMoved));
    assert_eq!(last(&fixture.origin, "main"), "From elsewhere");
}

#[test]
fn a_force_push_needs_the_id_of_what_it_replaces() {
    let fixture = fixture();
    commit(&fixture.demo, "Mine");
    // Git takes a name too, and would replace whatever it is by then.
    let named = fixture.force_push(Some("origin/main"));
    let problem = fixture.user.run(&named).unwrap_err().problem;
    assert_eq!(problem, Some(GitProblem::InvalidName("origin/main".into())));
}

#[test]
fn a_force_push_of_a_branch_never_seen_needs_it_to_be_absent() {
    let fixture = fixture();
    let target = fixture.tracking("gh-pages").push.unwrap();
    let pages = |expected| GitAction::ForcePush {
        branch: "gh-pages".into(),
        target: target.clone(),
        expected,
    };
    let other = fixture.demo.parent().unwrap().join("pages");
    let parent = fixture.demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "pages"]);
    git(&other, &["switch", "-q", "--orphan", "gh-pages"]);
    commit(&other, "Their pages");
    git(&other, &["push", "-q", "origin", "gh-pages"]);
    let failure = fixture.user.run(&pages(None)).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::RemoteMoved));
    assert_eq!(last(&fixture.origin, "gh-pages"), "Their pages");
    let theirs = git(&fixture.origin, &["rev-parse", "gh-pages"]);
    fixture
        .user
        .run(&pages(Some(fluxio_core::CommitId::new(&theirs))))
        .unwrap();
    assert_eq!(last(&fixture.origin, "gh-pages"), "Publish docs");
}

#[test]
fn every_remote_is_listed_with_its_addresses_as_soon_as_it_is_added() {
    let fixture = fixture();
    let repo = GixRepository::open(&fixture.demo).unwrap();
    git(&fixture.demo, &["config", "remote.settings.prune", "true"]);
    git(&fixture.demo, &["remote", "add", "backup", "/srv/a"]);
    let set = ["remote", "set-url", "--add", "--push", "backup", "/srv/b"];
    git(&fixture.demo, &set);
    let remotes = repo.remotes().unwrap();
    let names: Vec<_> = remotes.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["backup", "origin"]);
    let backup = Remote {
        name: "backup".into(),
        addresses: vec!["/srv/a".into()],
        push_addresses: vec!["/srv/b".into()],
        default_branch: None,
    };
    assert_eq!(remotes[0], backup);
}

#[test]
fn a_fetch_can_reach_a_single_remote() {
    let fixture = fixture();
    let origin = fixture.origin.to_str().unwrap();
    git(&fixture.demo, &["remote", "add", "backup", origin]);
    git(&fixture.demo, &["remote", "add", "gone", "/gone/x.git"]);
    let fetch = |remote: &str| {
        fixture.user.run(&GitAction::Fetch {
            remote: Some(remote.into()),
        })
    };
    fetch("backup").unwrap();
    assert!(!git(&fixture.demo, &["rev-parse", "backup/main"]).is_empty());
    assert!(fetch("gone").unwrap_err().message.contains("/gone/x.git"));
}

#[test]
fn a_failed_fetch_hides_the_password_of_the_address() {
    let fixture = fixture();
    let address = "http://me:secret@127.0.0.1:1/x.git";
    git(&fixture.demo, &["remote", "add", "web", address]);
    let failure = fixture.user.run(&GitAction::Fetch {
        remote: Some("web".into()),
    });
    let message = failure.unwrap_err().message;
    assert!(
        !message.contains("secret") && !message.is_empty(),
        "{message}"
    );
}

#[test]
fn a_remote_is_added_renamed_changed_then_removed() {
    let fixture = fixture();
    let demo = &fixture.demo;
    let run = |action: GitAction| fixture.user.run(&action).unwrap();
    run(GitAction::AddRemote {
        name: "backup".into(),
        address: "/srv/a".into(),
    });
    assert_eq!(git(demo, &["remote", "get-url", "backup"]), "/srv/a");
    run(GitAction::RenameRemote {
        from: "origin".into(),
        to: "home".into(),
    });
    let upstream = git(demo, &["rev-parse", "--abbrev-ref", "main@{upstream}"]);
    assert_eq!(upstream, "home/main");
    for (address, push) in [("/srv/b", false), ("/srv/c", true)] {
        run(GitAction::SetRemoteAddress {
            name: "backup".into(),
            address: address.into(),
            push,
        });
    }
    assert_eq!(git(demo, &["remote", "get-url", "backup"]), "/srv/b");
    let push = git(demo, &["remote", "get-url", "--push", "backup"]);
    assert_eq!(push, "/srv/c");
    run(GitAction::RemoveRemote {
        name: "home".into(),
    });
    assert_eq!(git(demo, &["remote"]), "backup");
    assert_eq!(fixture.tracking("main").upstream, None);
}

#[test]
fn a_remote_named_like_an_option_never_reaches_git() {
    let fixture = fixture();
    let failure = fixture.user.run(&GitAction::Fetch {
        remote: Some("--upload-pack=x".into()),
    });
    let problem = failure.unwrap_err().problem;
    assert!(matches!(problem, Some(GitProblem::InvalidName(_))));
}

#[test]
fn a_branch_follows_the_one_chosen_or_none() {
    let fixture = fixture();
    let set = |upstream: Option<&str>| {
        let upstream = upstream.map(str::to_owned);
        let branch = "main".into();
        fixture
            .user
            .run(&GitAction::SetUpstream { branch, upstream })
    };
    let followed = || fixture.tracking("main").upstream.map(|u| u.name);
    // A local branch of the same short name is not mistaken for it.
    git(&fixture.demo, &["branch", "origin/feature/export"]);
    set(Some("refs/remotes/origin/feature/export")).unwrap();
    assert_eq!(followed().as_deref(), Some("origin/feature/export"));
    set(None).unwrap();
    assert_eq!(followed(), None);
    assert!(set(Some("refs/remotes/origin/never")).is_err());
    assert!(set(Some("--unset-upstream")).is_err());
}

impl Fixture {
    /// Deletes `feature/export` on origin, as seen here.
    fn delete_export(&self) -> Result<PushReport, GitFailure> {
        let action = GitAction::DeleteRemoteBranch {
            name: "feature/export".into(),
            remote: "origin".into(),
            expected: CommitId::new(git(&self.demo, &["rev-parse", "origin/feature/export"])),
        };
        self.user.push_report(&action, &AtomicBool::new(false))
    }

    fn restore_export(&self, at: &str) -> Result<(), GitFailure> {
        self.user.run(&GitAction::RestoreRemoteBranch {
            name: "feature/export".into(),
            remote: "origin".into(),
            at: CommitId::new(at),
        })
    }

    fn export_on_origin(&self) -> String {
        let args = ["for-each-ref", "--format=%(objectname)"];
        git(
            &self.origin,
            &[&args[..], &["refs/heads/feature/export"]].concat(),
        )
    }
}

#[test]
fn a_remote_branch_is_deleted_then_sent_back() {
    let fixture = fixture();
    let was = fixture.export_on_origin();
    let report = fixture.delete_export().unwrap();
    assert_eq!(report.deleted, ["feature/export"]);
    assert_eq!(fixture.export_on_origin(), "");
    fixture.restore_export(&was).unwrap();
    assert_eq!(fixture.export_on_origin(), was);
    // Somebody may have made it again since, on another commit.
    let again = ["update-ref", "refs/heads/feature/export", "main"];
    git(&fixture.origin, &again);
    let failure = fixture.restore_export(&was).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::BranchOnRemote));
}

#[test]
fn a_remote_branch_that_moved_is_not_deleted() {
    let fixture = fixture();
    fixture.push_elsewhere("More");
    let refspec = ["update-ref", "refs/heads/feature/export", "main"];
    git(&fixture.origin, &refspec);
    let now = fixture.export_on_origin();
    let failure = fixture.delete_export().unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::DeletedMoved));
    assert_eq!(fixture.export_on_origin(), now);
}

#[test]
fn a_remote_branch_already_gone_leaves_no_trace_here() {
    let fixture = fixture();
    let gone = ["update-ref", "-d", "refs/heads/feature/export"];
    git(&fixture.origin, &gone);
    let report = fixture.delete_export().unwrap();
    assert_eq!(report.absent, ["feature/export"]);
    let trace = ["for-each-ref", "refs/remotes/origin/feature/export"];
    assert_eq!(git(&fixture.demo, &trace), "");
}

#[test]
fn the_server_says_why_it_keeps_a_branch() {
    let fixture = fixture();
    let refuse = ["config", "receive.denyDeletes", "true"];
    git(&fixture.origin, &refuse);
    let failure = fixture.delete_export().unwrap_err();
    assert_eq!(failure.problem, None);
    let said = "[remote rejected] (deletion prohibited)";
    assert!(failure.message.contains(said), "{}", failure.message);
}

#[test]
fn the_default_branch_of_a_remote_is_read() {
    let fixture = fixture();
    let default = || {
        let reader = GixRepository::open(&fixture.demo).unwrap();
        reader.remotes().unwrap()[0].default_branch.clone()
    };
    git(&fixture.demo, &["remote", "set-head", "origin", "--delete"]);
    assert_eq!(default(), None);
    git(&fixture.demo, &["remote", "set-head", "origin", "main"]);
    assert_eq!(default().as_deref(), Some("main"));
}
