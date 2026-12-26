//! GitFlow: finishing a branch, stopping halfway and undoing it.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{CommitId, FlowKind, FlowStep, OperationKind, RepositoryReader, Stop};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::ask::{News, Work};
use fluxio_git::finish_flow::{FinishFlow, FinishedFlow, Forecast};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    user: Git,
}

impl Fixture {
    /// `main` and `develop`, and a release on a commit of its own.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["config", "user.name", "Alice"]);
        git(&root, &["config", "user.email", "alice@example.test"]);
        let user = Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: root.clone(),
        };
        let fixture = Self { dir, root, user };
        fixture.commit("a.txt", "first\n");
        fixture.git(&["switch", "-q", "-c", "develop"]);
        fixture.commit("next.txt", "next\n");
        fixture.git(&["switch", "-q", "-c", "release/1.1"]);
        fixture.commit("version.txt", "1.1\n");
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root, args).trim().to_owned()
    }

    fn commit(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", &format!("write {file}")]);
    }

    fn commit_on(&self, branch: &str, file: &str, text: &str) {
        let now = self.git(&["branch", "--show-current"]);
        self.git(&["switch", "-q", branch]);
        self.commit(file, text);
        self.git(&["switch", "-q", &now]);
    }

    fn tip(&self, name: &str) -> CommitId {
        CommitId::new(self.git(&["rev-parse", name]))
    }

    fn release(&self) -> FinishFlow {
        FinishFlow {
            kind: FlowKind::Release,
            name: "1.1".into(),
            branch: "release/1.1".into(),
            at: self.tip("release/1.1"),
            into: ["main", "develop"].map(|b| (b.into(), self.tip(b))).into(),
            tag: Some(("v1.1".into(), "Version 1.1".into())),
            squash: None,
            keep: false,
            push: None,
        }
    }

    fn feature(&self) -> FinishFlow {
        FinishFlow {
            kind: FlowKind::Feature,
            into: vec![("develop".into(), self.tip("develop"))],
            tag: None,
            ..self.release()
        }
    }

    fn run(&self, action: &GitAction) -> Result<Option<FinishedFlow>, GitFailure> {
        let kept = self.user.run_keeping(action, &AtomicBool::new(false));
        kept.map(|kept| kept.flow.map(|flow| *flow))
    }

    fn finish(&self, finish: FinishFlow) -> Result<FinishedFlow, GitFailure> {
        let done = self.run(&GitAction::FinishFlow(Box::new(finish)));
        done.map(|done| done.unwrap())
    }

    /// Runs an action as the application does, which hears of the hooks.
    fn followed(&self, action: &GitAction, without_hooks: bool) -> Result<(), GitFailure> {
        let env = TerminalEnv {
            without_hooks,
            ..Default::default()
        };
        let (user, action) = (self.user.clone(), action.clone());
        let work = Work::<()>::start(None, Path::new("git"), env, move |env, _| {
            let user = Git {
                env,
                ..user.clone()
            };
            user.run(&action)
        });
        std::iter::from_fn(|| work.next())
            .find_map(|news| match news {
                News::Ended(result) => Some(result),
                _ => None,
            })
            .unwrap()
    }

    fn operation(&self) -> Option<fluxio_core::Operation> {
        GixRepository::open(&self.root)
            .unwrap()
            .operation()
            .unwrap()
    }

    /// Where every branch and tag is, what is checked out, and whether files are changed.
    fn state(&self) -> String {
        let refs = self.git(&["show-ref", "--heads", "--tags"]);
        let (head, status) = (
            self.git(&["symbolic-ref", "HEAD"]),
            self.git(&["status", "-s"]),
        );
        format!("{refs}\n{head}\n{status}")
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }

    fn hook(&self, name: &str, script: &str) {
        let path = self.root.join(".git/hooks").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    /// An empty server that has `main` and `develop`.
    fn server(&self) -> PathBuf {
        let server = self.dir.path().join("server.git");
        git(
            self.dir.path(),
            &["init", "-q", "--bare", server.to_str().unwrap()],
        );
        self.git(&["remote", "add", "origin", server.to_str().unwrap()]);
        self.git(&["push", "-q", "-u", "origin", "main", "develop"]);
        server
    }
}

fn is_tidy(root: &Path) -> bool {
    !root.join(".git/FLUXIO_GITFLOW").exists()
}

#[test]
fn a_release_goes_to_main_with_a_tag_then_to_develop() {
    let f = Fixture::new();
    let (main, develop, release) = (f.tip("main"), f.tip("develop"), f.tip("release/1.1"));
    f.finish(f.release()).unwrap();
    let parents = |name: &str| f.git(&["log", "-1", "--format=%P|%s", name]);
    assert_eq!(
        parents("main"),
        format!("{main} {release}|Merge branch 'release/1.1'")
    );
    assert_eq!(f.tip("v1.1^{commit}"), f.tip("main"));
    assert_eq!(
        f.git(&["tag", "-n", "-l", "v1.1"]),
        "v1.1            Version 1.1"
    );
    assert_eq!(
        parents("develop"),
        format!("{develop} {}|Merge tag 'v1.1' into develop", f.tip("main"))
    );
    assert_eq!(f.git(&["branch", "--show-current"]), "develop");
    assert_eq!(f.git(&["branch", "--list", "release/*"]), "");
    assert!(is_tidy(&f.root) && f.operation().is_none());
}

#[test]
fn a_feature_goes_to_develop_alone() {
    let f = Fixture::new();
    let main = f.tip("main");
    let feature = FinishFlow {
        keep: true,
        ..f.feature()
    };
    f.finish(feature).unwrap();
    assert_eq!(f.tip("main"), main);
    assert_eq!(
        f.git(&["log", "-1", "--format=%s", "develop"]),
        "Merge branch 'release/1.1' into develop"
    );
    assert_eq!(f.git(&["branch", "--list", "release/*"]), "release/1.1");
}

#[test]
fn a_feature_can_be_a_single_commit() {
    let f = Fixture::new();
    let develop = f.tip("develop");
    let feature = FinishFlow {
        squash: Some("All of it\n\nAnd why".into()),
        ..f.feature()
    };
    f.finish(feature).unwrap();
    assert_eq!(
        f.git(&["log", "-1", "--format=%P|%B", "develop"]),
        format!("{develop}|All of it\n\nAnd why")
    );
    assert_eq!(f.git(&["branch", "--list", "release/*"]), "");
}

#[test]
fn undoing_brings_the_branches_and_the_tag_back() {
    let f = Fixture::new();
    f.git(&["config", "branch.release/1.1.remote", "origin"]);
    f.git(&[
        "config",
        "branch.release/1.1.merge",
        "refs/heads/release/1.1",
    ]);
    let before = f.state();
    let finished = f.finish(f.release()).unwrap();
    assert_ne!(f.state(), before);
    let undo = GitAction::UndoFlow(Box::new(finished.clone()));
    f.run(&undo).unwrap();
    assert_eq!(f.state(), before);
    assert_eq!(f.git(&["config", "branch.release/1.1.remote"]), "origin");
    // Everything has moved: nothing goes back twice.
    let failure = f.run(&undo).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::FlowMoved));
    assert_eq!(f.state(), before);
}

#[test]
fn an_undo_never_takes_a_later_commit_away() {
    let f = Fixture::new();
    let finished = f.finish(f.release()).unwrap();
    f.commit("later.txt", "later\n");
    let after = f.state();
    let failure = f.run(&GitAction::UndoFlow(Box::new(finished))).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::FlowMoved));
    assert_eq!(f.state(), after);
}

/// The release and `develop` both write the same file.
fn stopped_on_develop() -> (Fixture, String) {
    let f = Fixture::new();
    f.commit_on("develop", "version.txt", "2.0\n");
    let before = f.state();
    let failure = f.finish(f.release()).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["version.txt"]);
    (f, before)
}

#[test]
fn a_conflict_waits_at_its_step_then_the_rest_is_done() {
    let (f, before) = stopped_on_develop();
    let operation = f.operation().unwrap();
    assert_eq!(operation.kind, OperationKind::Flow);
    assert_eq!(operation.stopped, None);
    let flow = operation.flow.unwrap();
    assert_eq!((flow.step, flow.joined.as_deref()), ((3, 4), Some("main")));
    assert_eq!(flow.at, FlowStep::Merge("develop".into()));
    f.write("version.txt", "2.0\n");
    f.git(&["add", "-A"]);
    let finished = f.run(&GitAction::Continue(OperationKind::Flow)).unwrap();
    assert_eq!(f.git(&["branch", "--list", "release/*"]), "");
    assert_eq!(
        f.git(&["log", "-1", "--format=%s", "develop"]),
        "Merge tag 'v1.1' into develop"
    );
    assert!(is_tidy(&f.root) && f.operation().is_none());
    f.run(&GitAction::UndoFlow(Box::new(finished.unwrap())))
        .unwrap();
    assert_eq!(f.state(), before);
}

#[test]
fn abort_puts_the_branches_and_the_tag_back() {
    let (f, before) = stopped_on_develop();
    f.run(&GitAction::Abort(OperationKind::Flow)).unwrap();
    assert_eq!(f.state(), before);
    assert!(is_tidy(&f.root) && f.operation().is_none());
}

#[test]
fn a_merge_ended_in_a_terminal_is_part_of_it() {
    let end = |f: &Fixture| {
        f.write("version.txt", "2.0\n");
        f.git(&["add", "-A"]);
        f.git(&["commit", "-q", "--no-edit"]);
        assert_eq!(f.operation().unwrap().stopped, Some(Stop::Between));
    };
    let (f, before) = stopped_on_develop();
    end(&f);
    f.run(&GitAction::Abort(OperationKind::Flow)).unwrap();
    assert_eq!(f.state(), before);
    let (f, _) = stopped_on_develop();
    end(&f);
    f.run(&GitAction::Continue(OperationKind::Flow)).unwrap();
    assert_eq!(f.git(&["branch", "--list", "release/*"]), "");
}

#[test]
fn a_conflict_in_a_single_commit_can_be_ended_or_stopped() {
    for ends in [true, false] {
        let f = Fixture::new();
        f.commit_on("develop", "version.txt", "2.0\n");
        let before = f.state();
        let feature = FinishFlow {
            squash: Some("Single".into()),
            ..f.feature()
        };
        assert!(f.finish(feature).unwrap_err().done);
        if ends {
            f.write("version.txt", "2.0 and 1.1\n");
            f.git(&["add", "-A"]);
            f.run(&GitAction::Continue(OperationKind::Flow)).unwrap();
            assert_eq!(f.git(&["log", "-1", "--format=%s", "develop"]), "Single");
        } else {
            f.run(&GitAction::Abort(OperationKind::Flow)).unwrap();
            assert_eq!(f.state(), before);
        }
        assert!(is_tidy(&f.root) && f.operation().is_none());
    }
}

#[test]
fn what_cannot_be_done_whole_is_not_started() {
    let f = Fixture::new();
    let refused = |finish: FinishFlow| {
        let before = f.state();
        let problem = f.finish(finish).unwrap_err().problem;
        assert_eq!(f.state(), before);
        assert!(is_tidy(&f.root));
        problem
    };
    f.write("a.txt", "changed\n");
    assert_eq!(refused(f.release()), Some(GitProblem::ChangesFirst));
    f.git(&["checkout", "-q", "a.txt"]);
    let mut late = f.release();
    late.into[0].1 = f.tip("develop");
    assert_eq!(refused(late), Some(GitProblem::HeadMoved));
    let elsewhere = f.dir.path().join("elsewhere");
    f.git(&[
        "worktree",
        "add",
        "-q",
        elsewhere.to_str().unwrap(),
        "develop",
    ]);
    let problem = refused(f.release());
    assert!(matches!(
        problem,
        Some(GitProblem::BranchInOtherWorktree(_))
    ));
    f.git(&["worktree", "remove", elsewhere.to_str().unwrap()]);
    f.git(&["tag", "v1.1", "main"]);
    assert_eq!(refused(f.release()), Some(GitProblem::TagExists));
}

#[test]
fn a_file_in_the_way_halfway_undoes_the_first_steps() {
    let f = Fixture::new();
    f.commit_on("develop", "only-there.txt", "there\n");
    f.write("only-there.txt", "mine, never added\n");
    let before = f.state();
    let failure = f.finish(f.release()).unwrap_err();
    assert_eq!(failure.files, ["only-there.txt"]);
    assert!(!failure.done);
    assert_eq!(f.state(), before);
    assert!(is_tidy(&f.root));
}

#[test]
fn everything_is_sent_at_once() {
    let f = Fixture::new();
    let server = f.server();
    let release = FinishFlow {
        push: Some("origin".into()),
        ..f.release()
    };
    f.finish(release).unwrap();
    for name in ["main", "develop", "v1.1"] {
        let there = git(&server, &["rev-parse", name]);
        assert_eq!(there.trim(), f.tip(name).as_str(), "{name}");
    }
}

#[test]
fn a_push_refused_waits_without_sending_anything() {
    let f = Fixture::new();
    let server = f.server();
    // Somebody else has pushed on develop.
    let other = f.dir.path().join("other");
    git(
        f.dir.path(),
        &[
            "clone",
            "-q",
            "-b",
            "develop",
            server.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
    git(&other, &["push", "-q"]);
    let there = git(&server, &["show-ref"]);
    let before = f.state();
    let release = || FinishFlow {
        push: Some("origin".into()),
        ..f.release()
    };
    let failure = f.finish(release()).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::PushRejected));
    assert_eq!(git(&server, &["show-ref"]), there);
    let flow = f.operation().unwrap().flow.unwrap();
    assert_eq!((flow.at, flow.step), (FlowStep::Push, (5, 5)));
    f.run(&GitAction::Abort(OperationKind::Flow)).unwrap();
    assert_eq!(f.state(), before);
    f.finish(release()).unwrap_err();
    // The merges stay, not sent.
    f.run(&GitAction::SkipCommit(OperationKind::Flow)).unwrap();
    assert!(is_tidy(&f.root) && f.operation().is_none());
    assert_eq!(f.tip("v1.1^{commit}"), f.tip("main"));
}

#[test]
fn a_hook_that_refuses_a_merge_leaves_it_waiting() {
    let f = Fixture::new();
    f.hook("commit-msg", "#!/bin/sh\necho no >&2\nexit 1\n");
    let before = f.state();
    let action = GitAction::FinishFlow(Box::new(f.release()));
    let failure = f.followed(&action, false).unwrap_err();
    let Some(GitProblem::Hook(hook)) = failure.problem else {
        panic!("{failure:?}");
    };
    let despite = action.despite(&hook.name).unwrap();
    assert_eq!(despite, GitAction::Continue(OperationKind::Flow));
    assert_eq!(f.operation().unwrap().flow.unwrap().step, (1, 4));
    f.run(&GitAction::Abort(OperationKind::Flow)).unwrap();
    assert_eq!(f.state(), before);
    f.followed(&action, false).unwrap_err();
    f.followed(&despite, true).unwrap();
    assert!(is_tidy(&f.root));
}

#[test]
fn a_finish_run_again_goes_on_with_its_push() {
    let f = Fixture::new();
    let server = f.server();
    let moved = server.with_extension("away");
    std::fs::rename(&server, &moved).unwrap();
    let release = FinishFlow {
        push: Some("origin".into()),
        ..f.release()
    };
    f.finish(release.clone()).unwrap_err();
    std::fs::rename(&moved, &server).unwrap();
    f.finish(release).unwrap();
    let there = git(&server, &["rev-parse", "develop"]);
    assert_eq!(there.trim(), f.tip("develop").as_str());
}

#[test]
fn conflicts_are_known_beforehand() {
    let f = Fixture::new();
    let before = f.state();
    let told = f.user.forecast_flow(&f.release());
    assert_eq!(told, [Forecast::Clean, Forecast::Clean]);
    f.commit_on("develop", "version.txt", "2.0\n");
    let told = f.user.forecast_flow(&f.release());
    let conflict = Forecast::Conflicts(vec!["version.txt".into()]);
    assert_eq!(told, [Forecast::Clean, conflict]);
    f.git(&["reset", "-q", "--hard"]);
    f.git(&["branch", "-f", "develop", "develop~1"]);
    assert_eq!(f.state(), before);
}
