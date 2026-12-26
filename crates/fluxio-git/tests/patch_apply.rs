mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{ChangeStatus, OperationKind, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::patch_apply::{Fit, ReadPatch};
use fluxio_git::programs::TerminalEnv;

/// A repository, and a patch of two commits made in a copy of it.
struct Fixture(tempfile::TempDir);

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

impl Fixture {
    fn new() -> Self {
        let fixture = Self(tempfile::tempdir().unwrap());
        let (here, there) = (fixture.here(), fixture.0.path().join("there"));
        std::fs::create_dir(&here).unwrap();
        git(&here, &["init", "-q", "-b", "main"]);
        git(&here, &["config", "user.name", "Dana"]);
        git(&here, &["config", "user.email", "dana@example.test"]);
        // Settings that change how patches are applied.
        git(&here, &["config", "apply.whitespace", "error"]);
        git(&here, &["config", "am.keepcr", "false"]);
        fixture.write("a.txt", LINES);
        fixture.write("windows.txt", "one\r\ntwo\r\n");
        fixture.write("old.txt", "gone\n");
        fixture.commit("First");
        git(fixture.0.path(), &["clone", "-q", "here", "there"]);
        let write = |name: &str, text: &str| std::fs::write(there.join(name), text).unwrap();
        write("a.txt", &LINES.replace('5', "five"));
        git(&there, &["commit", "-q", "-a", "-m", "Say five"]);
        write("a.txt", &LINES.replace('5', "FIVE "));
        write("windows.txt", "one\r\nTWO\r\n");
        write("n\u{e9}w.txt", "new\n");
        std::fs::remove_file(there.join("old.txt")).unwrap();
        git(&there, &["add", "-A"]);
        let author = "--author=Zo\u{e9} <zoe@example.test>";
        git(
            &there,
            &["commit", "-q", author, "-m", "Say it louder: \u{e9}"],
        );
        let range = "HEAD~2..HEAD";
        let mail = ["format-patch", "-q", "--binary", "--stdout", range];
        std::fs::write(fixture.patch(), raw(&there, &mail)).unwrap();
        let diff = raw(&there, &["diff", "--binary", "HEAD~2", "HEAD"]);
        std::fs::write(fixture.diff(), diff).unwrap();
        fixture
    }

    fn here(&self) -> PathBuf {
        self.0.path().join("here")
    }

    fn patch(&self) -> PathBuf {
        self.0.path().join("two.patch")
    }

    fn diff(&self) -> PathBuf {
        self.0.path().join("all.diff")
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.here().join(name), text).unwrap();
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.here().join(name)).unwrap()
    }

    fn commit(&self, message: &str) {
        git(&self.here(), &["add", "-A"]);
        git(&self.here(), &["commit", "-q", "-m", message]);
    }

    fn status(&self) -> String {
        let args = ["-c", "core.quotePath=false", "status", "--short", "-uall"];
        git(&self.here(), &args)
    }

    fn log(&self) -> String {
        git(&self.here(), &["log", "--format=%an: %s"])
    }

    fn git(&self) -> Git {
        Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.here(),
        }
    }

    fn read(&self, file: &Path) -> Result<ReadPatch, GitFailure> {
        self.git().read_patch(file, &AtomicBool::new(false))
    }

    fn apply(&self, file: &Path, commits: bool) -> Result<(), GitFailure> {
        let patch = self.read(file).unwrap().text;
        let commits = if commits { 2 } else { 0 };
        self.git().run(&GitAction::ApplyPatch { patch, commits })
    }

    fn operation(&self) -> Option<(OperationKind, Option<(usize, usize)>)> {
        let repo = GixRepository::open(&self.here()).unwrap();
        repo.operation().unwrap().map(|o| (o.kind, o.step))
    }
}

/// What git writes, as it is.
fn raw(folder: &Path, args: &[&str]) -> Vec<u8> {
    let mut command = std::process::Command::new("git");
    let output = command.current_dir(folder).args(args).output().unwrap();
    assert!(output.status.success());
    output.stdout
}

#[test]
fn a_patch_says_what_it_holds_and_changes_nothing() {
    let fixture = Fixture::new();
    let read = fixture.read(&fixture.patch()).unwrap();
    let commits: Vec<_> = read.commits.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(commits, ["Say five", "Say it louder: \u{e9}"]);
    let last = &read.commits[1];
    assert_eq!((last.author.as_str(), last.files), ("Zo\u{e9}", 4));
    assert_eq!((last.additions, last.deletions), (3, 3));
    assert_eq!((read.as_commits, read.as_files), (Fit::Clean, Fit::Clean));
    let read = fixture.read(&fixture.diff()).unwrap();
    assert!(read.commits.is_empty());
    let files = read.files.iter().map(|f| (f.path.as_str(), f.status));
    assert_eq!(
        files.collect::<Vec<_>>(),
        [
            ("a.txt", ChangeStatus::Modified),
            ("n\u{e9}w.txt", ChangeStatus::Added),
            ("old.txt", ChangeStatus::Deleted),
            ("windows.txt", ChangeStatus::Modified),
        ]
    );
    assert_eq!(fixture.status(), "");
    assert_eq!(fixture.operation(), None);
}

#[test]
fn commits_are_made_with_their_messages_and_their_authors() {
    let fixture = Fixture::new();
    // Not touched by the patch: it stays.
    fixture.write("mine.txt", "mine");
    fixture.apply(&fixture.patch(), true).unwrap();
    let log = fixture.log();
    assert!(
        log.starts_with("Zo\u{e9}: Say it louder: \u{e9}\n"),
        "{log}"
    );
    assert_eq!(log.lines().count(), 3);
    assert_eq!(fixture.text("windows.txt"), "one\r\nTWO\r\n");
    assert_eq!(fixture.status(), "?? mine.txt");
}

#[test]
fn only_the_files_change() {
    for diff in [false, true] {
        let fixture = Fixture::new();
        let file = if diff {
            fixture.diff()
        } else {
            fixture.patch()
        };
        fixture.apply(&file, false).unwrap();
        assert_eq!(
            fixture.status(),
            " M a.txt\n D old.txt\n M windows.txt\n?? n\u{e9}w.txt"
        );
        assert_eq!(fixture.log().lines().count(), 1);
        assert!(fixture.text("a.txt").contains("FIVE \n"));
    }
}

#[test]
fn a_patch_whose_lines_were_changed_on_the_way_is_read() {
    let fixture = Fixture::new();
    git(&fixture.here(), &["rm", "-q", "windows.txt"]);
    fixture.commit("Without Windows");
    let text = std::fs::read_to_string(fixture.diff()).unwrap();
    let text = &text[..text.find("diff --git a/windows.txt").unwrap()];
    let sent = fixture.0.path().join("sent.diff");
    std::fs::write(&sent, format!("\u{feff}{}", text.replace('\n', "\r\n"))).unwrap();
    assert_eq!(fixture.read(&sent).unwrap().as_files, Fit::Clean);
    fixture.apply(&sent, false).unwrap();
    assert!(fixture.text("a.txt").contains("FIVE \n"));
}

#[test]
fn a_conflict_is_foretold_then_resolved_or_given_up() {
    let fixture = Fixture::new();
    fixture.write("a.txt", &LINES.replace('5', "cinq"));
    fixture.commit("Say cinq");
    let read = fixture.read(&fixture.patch()).unwrap();
    assert_eq!(read.as_commits, Fit::Conflicts(vec!["a.txt".into()]));
    assert_eq!(
        read.as_files,
        Fit::Refused(GitProblem::PatchOneByOne),
        "two conflicts, one in the other"
    );
    let read = fixture.read(&fixture.diff()).unwrap();
    assert_eq!(read.as_files, Fit::Conflicts(vec!["a.txt".into()]));
    assert_eq!(fixture.status(), "");

    let failure = fixture.apply(&fixture.patch(), true).unwrap_err();
    assert!(failure.done);
    assert_eq!(failure.files, ["a.txt"]);
    let step = |step| Some((OperationKind::Patch, Some((step, 2))));
    assert_eq!(fixture.operation(), step(1));
    let repo = GixRepository::open(&fixture.here()).unwrap();
    assert_eq!(repo.conflict("a.txt").unwrap().right.summary, "Say five");
    fixture
        .git()
        .run(&GitAction::Abort(OperationKind::Patch))
        .unwrap();
    assert_eq!(
        (fixture.operation(), fixture.status()),
        (None, String::new())
    );

    fixture.apply(&fixture.patch(), true).unwrap_err();
    fixture.write("a.txt", &LINES.replace('5', "five"));
    git(&fixture.here(), &["add", "a.txt"]);
    fixture
        .git()
        .run(&GitAction::Continue(OperationKind::Patch))
        .unwrap();
    assert_eq!(fixture.log().lines().count(), 4);
    assert_eq!(fixture.operation(), None);
}

#[test]
fn a_diff_in_conflict_only_leaves_the_files_to_resolve_in_the_index() {
    let fixture = Fixture::new();
    fixture.write("a.txt", &LINES.replace('5', "cinq"));
    fixture.commit("Say cinq");
    let failure = fixture.apply(&fixture.diff(), false).unwrap_err();
    assert!(failure.done);
    assert_eq!(failure.files, ["a.txt"]);
    assert_eq!(
        fixture.status(),
        "UU a.txt\n D old.txt\n M windows.txt\n?? n\u{e9}w.txt"
    );
}

#[test]
fn what_cannot_be_applied_says_why() {
    let fixture = Fixture::new();
    let file = fixture.0.path().join("text.txt");
    std::fs::write(&file, "Hello\n").unwrap();
    let problem = fixture.read(&file).unwrap_err().problem;
    assert_eq!(problem, Some(GitProblem::PatchUnreadable));

    fixture.write("a.txt", "mine\n");
    let read = fixture.read(&fixture.patch()).unwrap();
    let over = Fit::Refused(GitProblem::PatchOverChanges(vec!["a.txt".into()]));
    assert_eq!((&read.as_commits, &read.as_files), (&over, &over));
    git(&fixture.here(), &["add", "a.txt"]);
    let read = fixture.read(&fixture.patch()).unwrap();
    assert_eq!(read.as_commits, Fit::Refused(GitProblem::StagedChanges));

    // Another repository: git does not have the files the patch starts from.
    let other = Fixture(tempfile::tempdir().unwrap());
    std::fs::create_dir(other.here()).unwrap();
    git(&other.here(), &["init", "-q", "-b", "main"]);
    git(&other.here(), &["config", "user.name", "Dana"]);
    git(
        &other.here(),
        &["config", "user.email", "dana@example.test"],
    );
    other.write("a.txt", "other\n");
    other.commit("Other");
    let read = other.read(&fixture.patch()).unwrap();
    let refused = Fit::Refused(GitProblem::PatchDoesNotFit);
    assert_eq!((&read.as_commits, &read.as_files), (&refused, &refused));
    for commits in [true, false] {
        let failure = other.apply(&fixture.patch(), commits).unwrap_err();
        assert_eq!(failure.problem, Some(GitProblem::PatchDoesNotFit));
        assert!(!failure.done);
        assert_eq!((other.operation(), other.status()), (None, String::new()));
    }
}

#[test]
fn a_patch_is_not_taken_back_from_files_changed_since() {
    let fixture = Fixture::new();
    let patch = fixture.read(&fixture.patch()).unwrap().text;
    let git = fixture.git();
    let apply = GitAction::ApplyPatch {
        patch: patch.clone(),
        commits: 0,
    };
    git.run(&apply).unwrap();
    let back = GitAction::TakePatchBack { patch };
    fixture.write("n\u{e9}w.txt", "mine\n");
    let problem = git.run(&back).unwrap_err().problem;
    assert_eq!(problem, Some(GitProblem::PatchChangedSince));
    assert!(fixture.text("a.txt").contains("FIVE"), "all or nothing");
    fixture.write("n\u{e9}w.txt", "new\n");
    git.run(&back).unwrap();
    assert_eq!(fixture.status(), "");
}
