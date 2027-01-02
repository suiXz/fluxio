//! The remote branches gone from the server, that a fetch takes away.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::{git, make_demo};
use fluxio_core::{CommitId, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem, PullMode};
use fluxio_git::journal::{GoneBranch, Journal};
use fluxio_git::local_merges::Accepted;
use fluxio_git::programs::TerminalEnv;

const FETCH: GitAction = GitAction::Fetch { remote: None };

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    origin: PathBuf,
    git: Git,
    journal: Journal,
}

/// The demo repository, that knows the branch `leaving` of its server and has one of its own.
fn fixture(prunes: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let origin = PathBuf::from(git(&demo, &["remote", "get-url", "origin"]).trim());
    git(&origin, &["branch", "leaving", "main"]);
    git(&origin, &["tag", "leaving-too", "main"]);
    git(&demo, &["fetch", "--tags", "origin"]);
    git(&demo, &["branch", "leaving", "origin/leaving"]);
    let journal = Journal::default();
    let env = TerminalEnv {
        prunes,
        journal: Some(journal.clone()),
        ..TerminalEnv::default()
    };
    let git = Git {
        program: "git".into(),
        env,
        root: demo.clone(),
    };
    Fixture {
        _dir: dir,
        demo,
        origin,
        git,
        journal,
    }
}

impl Fixture {
    fn delete_on_the_server(&self) {
        git(&self.origin, &["branch", "-D", "leaving"]);
        git(&self.origin, &["tag", "-d", "leaving-too"]);
    }

    fn gone(&self) -> Vec<GoneBranch> {
        let ran = self.journal.take();
        ran.into_iter().flat_map(|command| command.gone).collect()
    }
}

fn has(root: &Path, name: &str) -> bool {
    !git(root, &["for-each-ref", name]).trim().is_empty()
}

fn id(root: &Path, name: &str) -> CommitId {
    CommitId::new(git(root, &["rev-parse", name]).trim())
}

#[test]
fn a_fetch_takes_away_the_branch_and_says_where_it_was() {
    let f = fixture(true);
    let commit = id(&f.demo, "origin/leaving");
    f.git.run(&FETCH).unwrap();
    assert_eq!(f.gone(), []);
    f.delete_on_the_server();
    f.git.run(&FETCH).unwrap();
    assert!(!has(&f.demo, "refs/remotes/origin/leaving"));
    assert!(has(&f.demo, "refs/heads/leaving"), "the one of the user");
    assert!(has(&f.demo, "refs/tags/leaving-too"));
    let name = "origin/leaving".to_owned();
    assert_eq!(f.gone(), [GoneBranch { name, commit }]);
}

#[test]
fn the_journal_shows_the_command_without_the_settings_of_fluxio() {
    let f = fixture(true);
    f.git.run(&FETCH).unwrap();
    let ran = f.journal.take();
    assert_eq!(ran[0].line, "git fetch --all");
    assert!(ran[0].whole_line.contains("fetch.prune=true"));
}

#[test]
fn a_quiet_fetch_and_a_pull_do_it_too() {
    let f = fixture(true);
    f.delete_on_the_server();
    let changed = f.git.fetch_quietly(true, &AtomicBool::new(false));
    assert_eq!(changed, Ok(true));
    assert_eq!(f.gone().len(), 1);

    git(&f.origin, &["branch", "leaving", "main"]);
    f.git.run(&FETCH).unwrap();
    git(&f.demo, &["checkout", "--quiet", "--force", "leaving"]);
    git(&f.origin, &["branch", "-D", "leaving"]);
    let pull = GitAction::Pull {
        remote: "origin".into(),
        branch: "leaving".into(),
        upstream: "refs/remotes/origin/leaving".into(),
        mode: PullMode::Merge,
        stash: false,
        accepted: Accepted::default(),
    };
    let failure = f.git.run(&pull).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::UpstreamGone));
    assert_eq!(f.gone().len(), 1);
}

#[test]
fn turned_off_the_settings_of_git_decide() {
    let f = fixture(false);
    f.delete_on_the_server();
    f.git.run(&FETCH).unwrap();
    assert!(has(&f.demo, "refs/remotes/origin/leaving"));
    git(&f.demo, &["config", "fetch.prune", "true"]);
    f.git.run(&FETCH).unwrap();
    assert!(!has(&f.demo, "refs/remotes/origin/leaving"));
}

#[test]
fn a_remote_that_the_user_keeps_whole_stays_whole() {
    let f = fixture(true);
    git(&f.demo, &["config", "remote.origin.prune", "false"]);
    f.delete_on_the_server();
    f.git.run(&FETCH).unwrap();
    assert!(has(&f.demo, "refs/remotes/origin/leaving"));
}

#[test]
fn a_mirror_keeps_the_branches_and_the_tags_of_the_user() {
    let f = fixture(true);
    let copy = f.demo.with_file_name("mirror.git");
    let (from, to) = (f.origin.to_str().unwrap(), copy.to_str().unwrap());
    git(&f.demo, &["clone", "--quiet", "--mirror", from, to]);
    git(&copy, &["branch", "mine", "main"]);
    f.delete_on_the_server();
    let mirror = Git {
        root: copy.clone(),
        ..f.git.clone()
    };
    mirror.run(&FETCH).unwrap();
    for name in [
        "refs/heads/mine",
        "refs/heads/leaving",
        "refs/tags/leaving-too",
    ] {
        assert!(has(&copy, name), "{name}");
    }
}

/// `origin/HEAD` then names a branch that is no more.
#[test]
fn the_repository_still_opens_without_the_main_branch_of_the_server() {
    let f = fixture(true);
    let head = ["symbolic-ref", "refs/remotes/origin/HEAD"];
    git(&f.demo, &[head[0], head[1], "refs/remotes/origin/leaving"]);
    f.delete_on_the_server();
    f.git.run(&FETCH).unwrap();
    assert_eq!(f.gone().len(), 1);
    let repo = GixRepository::open(&f.demo).unwrap();
    repo.history().unwrap();
    let refs = repo.refs().unwrap();
    assert!(!refs.iter().any(|r| r.name == "origin/leaving"));
}
