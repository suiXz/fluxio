mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::{git, make_demo};
use fluxio_git::actions::{Git, GitAction, PullMode};
use fluxio_git::journal::{CommandEnd, Journal, RanCommand};
use fluxio_git::local_merges::Accepted;
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    git: Git,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let env = TerminalEnv {
        journal: Some(Journal::default()),
        ..Default::default()
    };
    let git = Git {
        program: "git".into(),
        env,
        root: demo.clone(),
    };
    Fixture {
        _dir: dir,
        demo,
        git,
    }
}

impl Fixture {
    fn ran(&self) -> Vec<RanCommand> {
        self.git.env.journal.as_ref().unwrap().take()
    }

    fn origin(&self) -> PathBuf {
        Path::new(&git(&self.demo, &["remote", "get-url", "origin"])).to_owned()
    }
}

const FETCH: GitAction = GitAction::Fetch { remote: None };

#[test]
fn a_command_is_kept_with_what_git_answered_even_when_it_went_well() {
    let fixture = fixture();
    let branch = "gh-pages".to_owned();
    fixture.git.run(&GitAction::Switch { branch }).unwrap();
    let ran = fixture.ran();
    let [switch] = ran.as_slice() else {
        panic!("{ran:?}");
    };
    assert!(switch.line.starts_with("git "), "{switch:?}");
    assert!(switch.line.contains("gh-pages"), "{switch:?}");
    assert_eq!(switch.end, CommandEnd::Code(0));
    assert!(switch.said.contains("gh-pages"), "{switch:?}");
    assert!(switch.lasted > Duration::ZERO && switch.began.seconds > 0);
    assert_eq!(fixture.ran(), []);
}

#[test]
fn an_action_gives_each_of_its_commands_in_order_and_no_reading() {
    let fixture = fixture();
    let other = fixture.demo.with_file_name("elsewhere");
    let origin = fixture.origin();
    git(
        &fixture.demo,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &["commit", "-q", "--allow-empty", "-m", "Elsewhere"],
    );
    git(&other, &["push", "-q", "origin", "HEAD"]);
    git(&fixture.demo, &["reset", "-q", "--hard", "origin/main"]);
    let pull = GitAction::Pull {
        branch: "main".into(),
        remote: "origin".into(),
        upstream: "refs/remotes/origin/main".into(),
        mode: PullMode::FastForward,
        stash: false,
        accepted: Accepted::default(),
    };
    fixture.git.run(&pull).unwrap();
    let ran = fixture.ran();
    let lines: Vec<_> = ran.iter().map(|ran| ran.line.as_str()).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("git fetch"), "{lines:?}");
    assert_eq!(lines[1], "git merge --ff-only refs/remotes/origin/main");
}

#[test]
fn a_failure_keeps_its_code_and_hides_the_password() {
    let fixture = fixture();
    let address = "https://alice:s3cret@127.0.0.1:1/demo.git";
    let add = GitAction::AddRemote {
        name: "mine".into(),
        address: address.into(),
    };
    fixture.git.run(&add).unwrap();
    let remote = Some("mine".to_owned());
    fixture.git.run(&GitAction::Fetch { remote }).unwrap_err();
    let ran = fixture.ran();
    assert!(!format!("{ran:?}").contains("s3cret"), "{ran:?}");
    let last = ran.last().unwrap();
    assert!(matches!(last.end, CommandEnd::Code(code) if code != 0));
    assert!(last.said.contains("127.0.0.1"), "{last:?}");
}

#[test]
fn a_command_that_is_stopped_or_that_cannot_start_is_told_apart() {
    let mut fixture = fixture();
    git(
        &fixture.demo,
        &["remote", "set-url", "origin", "ssh://nobody.test/repo"],
    );
    git(
        &fixture.demo,
        &["config", "core.sshCommand", "sleep 30; true"],
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let (flag, user) = (cancelled.clone(), fixture.git.clone());
    let run = std::thread::spawn(move || user.run_until(&FETCH, &flag));
    std::thread::sleep(Duration::from_millis(500));
    cancelled.store(true, Ordering::Relaxed);
    run.join().unwrap().unwrap_err();
    assert_eq!(fixture.ran()[0].end, CommandEnd::Stopped);

    fixture.git.program = "/gone/git".into();
    fixture.git.run(&FETCH).unwrap_err();
    assert_eq!(fixture.ran()[0].end, CommandEnd::NotStarted);
}
