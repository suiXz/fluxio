//! The hooks that git runs: named when they fail, stopped with all they started.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{git, make_demo};
use fluxio_core::{CommitId, PushTarget};
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem, MergeMode};
use fluxio_git::ask::{News, Work};
use fluxio_git::hook_run::{FailedHook, HookTrouble, RunningHook};
use fluxio_git::programs::TerminalEnv;

/// Writes a file next to the repository once a stopped hook should be long gone.
const LONG: &str = "echo checking; (sleep 4; echo late > ../late) & wait";

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = make_demo(dir.path());
        for (key, value) in [
            ("user.name", "Ada"),
            ("user.email", "ada@example.com"),
            ("core.hooksPath", ".git/hooks"),
        ] {
            git(&root, &["config", key, value]);
        }
        Self { dir, root }
    }

    fn hook(&self, name: &str, script: &str) {
        let file = self.root.join(".git/hooks").join(name);
        fluxio_testkit::write_script(&file, script);
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.root.join(path), text).unwrap();
        git(&self.root, &["add", path]);
    }

    fn head(&self) -> String {
        git(&self.root, &["rev-parse", "HEAD"])
    }

    fn run(&self, action: GitAction) -> Heard {
        self.run_until(action, Arc::default(), |_| {})
    }

    /// Runs an action to its end; `slow` hears of each hook that takes long.
    fn run_until(
        &self,
        action: GitAction,
        cancelled: Arc<AtomicBool>,
        slow: impl Fn(&RunningHook),
    ) -> Heard {
        let root = self.root.clone();
        let program = Path::new("git");
        let work = Work::<()>::start(None, program, TerminalEnv::default(), move |env, _| {
            let program = "git".into();
            let root = root.clone();
            Git { program, env, root }.run_until(&action, &cancelled)
        });
        let mut heard = Heard::default();
        while let Some(news) = work.next() {
            match news {
                News::Hook(Some(hook)) => {
                    slow(&hook);
                    heard.slow.push(hook.name);
                }
                News::HookFailed(hook) => heard.late = Some(*hook),
                News::Ended(result) => heard.result = Some(result),
                _ => {}
            }
        }
        heard
    }
}

#[derive(Default)]
struct Heard {
    slow: Vec<String>,
    late: Option<FailedHook>,
    result: Option<Result<(), GitFailure>>,
}

impl Heard {
    fn is_done(&self) -> bool {
        matches!(self.result, Some(Ok(())))
    }

    fn refusal(self) -> (FailedHook, String) {
        let failure = self.result.unwrap().unwrap_err();
        match failure.problem {
            Some(GitProblem::Hook(hook)) => (*hook, failure.message),
            problem => panic!("no hook but {problem:?}: {}", failure.message),
        }
    }
}

fn commit() -> GitAction {
    GitAction::Commit {
        message: "Work".into(),
    }
}

/// Waits until a program that was not stopped would have shown it, then says whether it has.
fn lived_on(fixture: &Fixture, since: Instant) -> bool {
    let limit = Duration::from_secs(7).saturating_sub(since.elapsed());
    std::thread::sleep(limit);
    fixture.dir.path().join("late").exists()
}

#[test]
fn a_hook_that_refuses_is_named() {
    let fixture = Fixture::new();
    fixture.hook("commit-msg", "echo 'no ticket' >&2; exit 3");
    fixture.write("README.md", "x\n");
    let head = fixture.head();
    let (hook, message) = fixture.run(commit()).refusal();
    assert_eq!((hook.name.as_str(), hook.code), ("commit-msg", 3));
    assert_eq!(hook.why, HookTrouble::Refused);
    assert!(hook.file.ends_with("commit-msg") && hook.file.exists());
    assert_eq!(message, "no ticket");
    assert_eq!(fixture.head(), head);
}

#[test]
fn a_hook_that_calls_a_missing_program_says_so() {
    let fixture = Fixture::new();
    fixture.hook("pre-commit", "nosuchprogram --check");
    fixture.write("README.md", "x\n");
    let (hook, _) = fixture.run(commit()).refusal();
    assert_eq!(hook.why, HookTrouble::MissingProgram);
}

#[test]
fn a_hook_that_fails_once_the_commit_is_made_is_told() {
    let fixture = Fixture::new();
    fixture.hook("post-commit", "echo 'no tags' >&2; exit 4");
    fixture.write("README.md", "x\n");
    let head = fixture.head();
    let heard = fixture.run(commit());
    assert!(heard.is_done());
    let hook = heard.late.unwrap();
    assert_eq!((hook.name.as_str(), hook.code), ("post-commit", 4));
    assert_eq!(hook.said, "no tags");
    assert_ne!(fixture.head(), head);
}

#[test]
fn a_hook_that_does_well_is_not_told() {
    let fixture = Fixture::new();
    fixture.hook("pre-commit", "exit 0");
    fixture.write("README.md", "x\n");
    let heard = fixture.run(commit());
    assert!(heard.is_done() && heard.late.is_none() && heard.slow.is_empty());
}

#[test]
fn a_slow_hook_is_stopped_with_what_it_started() {
    let fixture = Fixture::new();
    fixture.hook("pre-commit", LONG);
    fixture.write("README.md", "x\n");
    let (head, begun) = (fixture.head(), Instant::now());
    let heard = fixture.run_until(commit(), Arc::default(), |hook| {
        assert_eq!(hook.name, "pre-commit");
        assert_eq!(hook.lines, ["checking"]);
        hook.stop();
    });
    assert!(!heard.slow.is_empty());
    let (hook, _) = heard.refusal();
    assert_eq!(hook.why, HookTrouble::Stopped);
    assert_eq!(fixture.head(), head);
    // Still staged, and git has left nothing locked.
    assert_eq!(
        git(&fixture.root, &["diff", "--cached", "--name-only"]),
        "README.md"
    );
    assert!(!fixture.root.join(".git/index.lock").exists());
    assert!(!lived_on(&fixture, begun));
}

#[test]
fn a_hook_stopped_once_the_commit_is_made_leaves_the_commit() {
    let fixture = Fixture::new();
    fixture.hook("post-commit", LONG);
    fixture.write("README.md", "x\n");
    let head = fixture.head();
    let heard = fixture.run_until(commit(), Arc::default(), RunningHook::stop);
    assert!(heard.is_done());
    assert_eq!(heard.late.unwrap().why, HookTrouble::Stopped);
    assert_ne!(fixture.head(), head);
}

#[test]
fn a_merge_whose_hook_is_stopped_leaves_nothing_behind() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    git(root, &["checkout", "-q", "-b", "side"]);
    fixture.write("side.txt", "x\n");
    git(root, &["commit", "-q", "-m", "Side"]);
    let side = CommitId::new(git(root, &["rev-parse", "HEAD"]));
    git(root, &["checkout", "-q", "-"]);
    fixture.hook("pre-merge-commit", LONG);
    let head = fixture.head();
    let merge = GitAction::Merge {
        commit: side,
        mode: MergeMode::NoFastForward,
        message: "Merge side".into(),
    };
    let heard = fixture.run_until(merge, Arc::default(), RunningHook::stop);
    let (hook, _) = heard.refusal();
    assert_eq!(hook.why, HookTrouble::Stopped);
    assert_eq!(fixture.head(), head);
    assert!(!root.join(".git/MERGE_HEAD").exists());
    assert!(!root.join("side.txt").exists());
}

#[test]
fn a_series_whose_hook_is_stopped_comes_back_to_its_start() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    git(root, &["checkout", "-q", "-b", "side"]);
    let mut commits = Vec::new();
    for name in ["one.txt", "two.txt"] {
        fixture.write(name, "x\n");
        git(root, &["commit", "-q", "-m", name]);
        commits.push(CommitId::new(fixture.head()));
    }
    git(root, &["checkout", "-q", "-"]);
    // The first commit goes through.
    let slow_second = format!("test -f one.done || {{ touch one.done; exit 0; }}; {LONG}");
    fixture.hook("prepare-commit-msg", &slow_second);
    let head = fixture.head();
    let pick = GitAction::CherryPick {
        commits,
        mainline: None,
    };
    let heard = fixture.run_until(pick, Arc::default(), RunningHook::stop);
    let (hook, _) = heard.refusal();
    assert_eq!(hook.why, HookTrouble::Stopped);
    assert_eq!(fixture.head(), head);
    assert!(!root.join(".git/sequencer").exists());
    assert!(!root.join(".git/CHERRY_PICK_HEAD").exists());
}

#[test]
fn a_cancelled_push_stops_its_hook() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    let server = fixture.dir.path().join("server.git");
    git(root, &["init", "-q", "--bare", &server.to_string_lossy()]);
    git(
        root,
        &["remote", "add", "server", &server.to_string_lossy()],
    );
    fixture.hook("pre-push", LONG);
    let push = GitAction::Push {
        branch: git(root, &["branch", "--show-current"]),
        target: PushTarget {
            remote: "server".into(),
            branch: "work".into(),
            follow: false,
        },
    };
    let (cancelled, begun) = (Arc::new(AtomicBool::new(false)), Instant::now());
    let cancel = cancelled.clone();
    let heard = fixture.run_until(push, cancelled, move |_| {
        cancel.store(true, Ordering::Relaxed)
    });
    assert_eq!(heard.result, Some(Err(GitFailure::default())));
    assert_eq!(git(&server, &["for-each-ref"]), "");
    assert!(!lived_on(&fixture, begun));
}
