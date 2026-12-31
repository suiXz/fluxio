//! A repository that has only the last commits, and how it gets the others.

mod common;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::RepositoryReader;
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::create::{CloneRequest, CloneScope, Creator};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    source: PathBuf,
    copy: PathBuf,
}

/// A clone of the last two commits of a repository with 70 of them, and a branch `side` on the 10th.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let source = base.join("source");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-q", "-b", "main"]);
    for i in 1..=70 {
        std::fs::write(source.join("file"), format!("{i}\nstays\n")).unwrap();
        git(&source, &["add", "file"]);
        git(&source, &["commit", "-q", "-m", &format!("c{i}")]);
        if i == 10 {
            git(&source, &["branch", "side"]);
        }
    }
    let request = CloneRequest {
        address: source.display().to_string(),
        folder: base.join("copy"),
        submodules: false,
        scope: CloneScope::LastCommits(NonZeroU32::new(2).unwrap()),
        without_folders: false,
        profile: None,
    };
    let creator = Creator {
        program: "git".into(),
        env: TerminalEnv::default(),
    };
    let never = AtomicBool::new(false);
    creator.clone_repository(&request, &never, |_| {}).unwrap();
    Fixture {
        _dir: dir,
        source,
        copy: request.folder,
    }
}

impl Fixture {
    fn deepen(&self, whole: bool) {
        let git = Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.copy.clone(),
        };
        let remote = "origin".into();
        git.run(&GitAction::Deepen { remote, whole }).unwrap();
    }
}

fn summaries(repo: &GixRepository) -> Vec<String> {
    let commits = repo.commits().unwrap();
    let mut summaries: Vec<_> = commits.into_iter().map(|c| c.summary).collect();
    summaries.sort();
    summaries
}

#[test]
fn a_clone_of_the_last_commits_has_those_of_every_branch() {
    let f = fixture();
    let repo = GixRepository::open(&f.copy).unwrap();
    assert!(repo.is_shallow());
    assert_eq!(summaries(&repo), ["c10", "c69", "c70", "c9"]);
    let commits = repo.commits().unwrap();
    let first = commits.iter().find(|c| c.summary == "c69").unwrap();
    assert!(first.parents.is_empty(), "its parent is not here");
    // A commit made meanwhile on a branch still comes.
    git(&f.source, &["checkout", "-q", "side"]);
    git(&f.source, &["commit", "-q", "--allow-empty", "-m", "later"]);
    git(&f.copy, &["fetch", "-q"]);
    assert!(summaries(&repo).contains(&"later".to_owned()));
}

#[test]
fn what_is_read_stops_where_the_history_does() {
    let f = fixture();
    let repo = GixRepository::open(&f.copy).unwrap();
    let commits = repo.commits().unwrap();
    let [last, first] =
        ["c70", "c69"].map(|name| commits.iter().find(|c| c.summary == name).unwrap());
    let blame = repo.blame(&last.id, "file").unwrap();
    let origins: Vec<_> = blame.origins.iter().map(|o| &*o.commit.summary).collect();
    assert_eq!(origins.len(), 2);
    assert!(origins.contains(&"c69"), "{origins:?}");
    let history = repo.file_history(&last.id, "file").unwrap();
    assert_eq!(history.len(), 2);
    let details = repo.commit_details(&first.id).unwrap();
    assert!(details.commit.parents.is_empty());
    assert_eq!(details.changes.len(), 1);
}

#[test]
fn older_commits_come_some_at_a_time_or_all_at_once() {
    let f = fixture();
    let repo = GixRepository::open(&f.copy).unwrap();
    f.deepen(false);
    assert_eq!(repo.commits().unwrap().len(), 62);
    assert!(repo.is_shallow());
    f.deepen(true);
    assert_eq!(repo.commits().unwrap().len(), 70);
    assert!(!repo.is_shallow());
}

#[test]
fn commits_known_from_a_short_history_get_their_parents_once_it_is_whole() {
    let fixture = fixture();
    let ids = |h: &fluxio_core::History| (0..h.len()).map(|row| h.id(row)).collect::<Vec<_>>();
    let open = || GixRepository::open(&fixture.copy).unwrap();
    let short = open().history().unwrap();
    fixture.deepen(true);
    let whole = open().history().unwrap();
    assert!(whole.len() > short.len());
    assert_eq!(ids(&open().history_knowing(&short).unwrap()), ids(&whole));

    // And the other way round.
    git(
        &fixture.copy,
        &["fetch", "-q", "--depth", "3", "origin", "main"],
    );
    let short = open().history().unwrap();
    assert!(short.len() < whole.len());
    assert_eq!(ids(&open().history_knowing(&whole).unwrap()), ids(&short));
}
