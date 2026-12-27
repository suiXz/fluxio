//! A repository whose old files are still on the server, and how they come.

mod common;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{
    ChangeStatus, CommitId, DiffSource, FileChange, FileContent, ReadError, RepositoryReader,
};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::create::{CloneRequest, CloneScope, Creator};
use fluxio_git::on_demand::receive;
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    source: PathBuf,
    copy: PathBuf,
    sent_all: bool,
}

const LINES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

/// A clone without the old files of: `old.txt` written, changed, renamed `new.txt` with a change,
/// then changed again.
fn fixture(server_knows: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let source = base.join("source");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-q", "-b", "main"]);
    let allowed = server_knows.to_string();
    git(&source, &["config", "uploadpack.allowFilter", &allowed]);
    let commit = |message: &str| {
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-q", "-m", message]);
    };
    let write = |name: &str, text: String| std::fs::write(source.join(name), text).unwrap();
    write("old.txt", LINES.into());
    commit("c1");
    write("old.txt", LINES.replace("one", "ONE"));
    commit("c2");
    std::fs::remove_file(source.join("old.txt")).unwrap();
    let renamed = LINES.replace("one", "ONE").replace("two", "TWO");
    write("new.txt", renamed.clone());
    commit("c3");
    write("new.txt", renamed.replace("three", "THREE"));
    commit("c4");
    let request = CloneRequest {
        address: source.display().to_string(),
        folder: base.join("copy"),
        submodules: false,
        scope: CloneScope::FilesOnDemand,
        without_folders: false,
        profile: None,
    };
    let creator = Creator {
        program: "git".into(),
        env: TerminalEnv::default(),
    };
    let never = AtomicBool::new(false);
    let sent_all = std::cell::Cell::new(false);
    let heard = |news: fluxio_git::create::CloneProgress| sent_all.set(news.sends_all);
    creator.clone_repository(&request, &never, heard).unwrap();
    Fixture {
        _dir: dir,
        source,
        copy: request.folder,
        sent_all: sent_all.get(),
    }
}

impl Fixture {
    fn open(&self) -> GixRepository {
        GixRepository::open(&self.copy).unwrap()
    }

    fn commit(&self, name: &str) -> CommitId {
        CommitId::new(git(&self.source, &["rev-parse", name]).trim())
    }

    fn receive(&self, files: &[String]) -> Result<(), fluxio_git::actions::GitFailure> {
        let (env, never) = (TerminalEnv::default(), AtomicBool::new(false));
        receive("git".as_ref(), &env, &self.copy, files, &never)
    }

    /// Reads as the application does: what is missing comes, then it reads again.
    /// Also tells how many trips to the server it took.
    fn read<T>(&self, read: impl Fn(&GixRepository) -> Result<T, ReadError>) -> (T, usize) {
        for trips in 0..10 {
            match read(&self.open()) {
                Ok(answer) => return (answer, trips),
                Err(ReadError::NotReceived { files, .. }) => self.receive(&files).unwrap(),
                Err(err) => panic!("{err}"),
            }
        }
        panic!("it never has enough");
    }

    fn lose_server(&self) {
        std::fs::rename(&self.source, self.source.with_file_name("gone")).unwrap();
    }
}

fn changes(repo: &GixRepository, id: &CommitId) -> Vec<FileChange> {
    repo.commit_details(id).unwrap().changes
}

#[test]
fn a_commit_lists_its_files_without_the_server() {
    let fixture = fixture(true);
    assert!(!fixture.sent_all);
    let (second, third) = (fixture.commit("main~2"), fixture.commit("main~1"));
    fixture.lose_server();
    let repo = fixture.open();
    let listed = changes(&repo, &second);
    assert_eq!(listed[0].path, "old.txt");
    assert!(listed[0].is_missing && !listed[0].is_binary);
    // Told apart: comparing them would take their content.
    let listed: Vec<_> = changes(&repo, &third).iter().map(|c| c.status).collect();
    assert_eq!(listed, [ChangeStatus::Added, ChangeStatus::Deleted]);
}

#[test]
fn both_versions_of_a_file_come_together() {
    let fixture = fixture(true);
    let id = fixture.commit("main~2");
    let Err(ReadError::NotReceived { files, .. }) = fixture.open().file_diff(&id, "old.txt") else {
        panic!("it cannot be here");
    };
    assert_eq!(files.len(), 2);
    let (diff, trips) = fixture.read(|repo| repo.file_diff(&id, "old.txt"));
    assert_eq!((diff.hunks.len(), trips), (1, 1));
    let change = &changes(&fixture.open(), &id)[0];
    assert_eq!((change.additions, change.is_missing), (1, false));
}

#[test]
fn an_old_file_comes_when_it_is_shown() {
    let fixture = fixture(true);
    let id = fixture.commit("main~3");
    let (content, trips) = fixture.read(|repo| repo.file_content(&id, "old.txt"));
    let lines = LINES.lines().map(str::to_owned).collect();
    assert_eq!((content, trips), (FileContent::Text(lines), 1));
}

#[test]
fn history_and_blame_follow_a_rename_in_few_trips() {
    let fixture = fixture(true);
    let id = fixture.commit("main");
    let (history, trips) = fixture.read(|repo| repo.file_history(&id, "new.txt"));
    assert_eq!((history.len(), trips), (4, 1));
    assert_eq!(history[1].status, ChangeStatus::Renamed);

    let fixture = self::fixture(true);
    let id = fixture.commit("main");
    let (blame, trips) = fixture.read(|repo| repo.blame(&id, "new.txt"));
    assert_eq!((blame.origins.len(), trips), (4, 2));
}

#[test]
fn uncommitted_changes_are_listed_without_the_server() {
    let fixture = fixture(true);
    let first = fixture.commit("main~3");
    // The index asks for a file of the first commit, moved and still on the server.
    let old = git(&fixture.copy, &["rev-parse", &format!("{first}:old.txt")]);
    let entry = format!("100644,{},moved.txt", old.trim());
    git(&fixture.copy, &["rm", "-q", "--cached", "new.txt"]);
    git(
        &fixture.copy,
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    fixture.lose_server();
    let changes = fixture.open().working_changes().unwrap();
    let staged = changes.staged.iter();
    let staged: Vec<_> = staged.map(|c| (c.path.as_str(), c.is_missing)).collect();
    assert_eq!(staged, [("moved.txt", true), ("new.txt", false)]);
}

#[test]
fn without_the_server_the_action_says_what_it_lacks() {
    let fixture = fixture(true);
    let at = fixture.commit("main~3");
    git(&fixture.copy, &["tag", "first", at.as_str()]);
    fixture.lose_server();
    assert!(fixture.receive(&["0".repeat(40)]).is_err());
    let git = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: fixture.copy.clone(),
    };
    let tag = "first".into();
    let failure = git.run(&GitAction::Detach { tag, at }).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::FilesNotReceived));
}

#[test]
fn a_server_that_cannot_leave_files_out_sends_them_all() {
    let fixture = fixture(false);
    assert!(fixture.sent_all);
    let id = fixture.commit("main~2");
    assert!(!changes(&fixture.open(), &id)[0].is_missing);
}

#[test]
fn a_repository_that_has_its_files_receives_nothing() {
    let fixture = fixture(false);
    git(
        &fixture.copy,
        &["config", "--remove-section", "remote.origin"],
    );
    fixture.receive(&["0".repeat(40)]).unwrap();
}

#[test]
fn the_files_on_disk_are_compared_without_the_server() {
    let fixture = fixture(true);
    let id = fixture.commit("main~1");
    std::fs::write(fixture.copy.join("new.txt"), "changed\n").unwrap();
    let source = DiffSource::Now {
        from: id.clone(),
        backwards: false,
    };
    let Err(ReadError::NotReceived { .. }) = fixture.open().file_versions(&source, "new.txt")
    else {
        panic!("it cannot be here");
    };
    let away = fixture.source.with_file_name("gone");
    std::fs::rename(&fixture.source, &away).unwrap();
    let changes = fixture.open().compare_with_now(&id, false).unwrap();
    assert_eq!((changes.len(), changes[0].is_missing), (1, true));
    std::fs::rename(&away, &fixture.source).unwrap();
    let read = |repo: &GixRepository| repo.compare_with_now_file_diff(&id, false, "new.txt");
    let (diff, trips) = fixture.read(read);
    assert_eq!((diff.hunks.len(), trips), (1, 1));
}
