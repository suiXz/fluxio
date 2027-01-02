//! Taking back some lines of an older commit, in the file as it is now.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, DiffLine, LineKind, ReadError, RepositoryReader, RevertedLines};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::discard::DiscardedPart;
use fluxio_git::programs::TerminalEnv;
use fluxio_testkit::git;

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n";

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
}

/// A repository with "a.txt", of twelve lines.
fn open() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    let f = Fixture { _dir: dir, repo };
    f.commit("a.txt", LINES);
    f
}

impl Fixture {
    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        std::fs::write(self.repo.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        String::from_utf8(std::fs::read(self.repo.join(name)).unwrap()).unwrap()
    }

    fn commit(&self, name: &str, text: impl AsRef<[u8]>) -> CommitId {
        self.write(name, text);
        self.commit_all()
    }

    fn commit_all(&self) -> CommitId {
        git(&self.repo, &["add", "-A"]);
        git(&self.repo, &["commit", "-q", "-m", "a change"]);
        CommitId::new(git(&self.repo, &["rev-parse", "HEAD"]).trim())
    }

    /// Reverts the lines that `is_taken` keeps among those the commit changed.
    fn ask(
        &self,
        id: &CommitId,
        path: &str,
        is_taken: impl Fn(&DiffLine) -> bool,
    ) -> Result<RevertedLines, ReadError> {
        let reader = GixRepository::open(&self.repo).unwrap();
        let hunks = reader.file_diff(id, path)?.hunks;
        let lines = hunks.into_iter().flat_map(|hunk| hunk.lines);
        let lines: Vec<DiffLine> = lines
            .filter(|line| line.kind != LineKind::Context && is_taken(line))
            .collect();
        reader.revert_lines(id, path, &lines)
    }

    /// The name and the text of the file to write.
    fn ready(
        &self,
        id: &CommitId,
        path: &str,
        is_taken: impl Fn(&DiffLine) -> bool,
    ) -> (String, String) {
        match self.ask(id, path, is_taken).unwrap() {
            RevertedLines::Ready { path, content } => {
                assert_eq!(content.before, self.read(&path).into_bytes());
                (path, String::from_utf8(content.after).unwrap())
            }
            other => panic!("{other:?}"),
        }
    }
}

fn all(_: &DiffLine) -> bool {
    true
}

fn is_whole_only(result: Result<RevertedLines, ReadError>) -> bool {
    matches!(result, Err(ReadError::NotSplittable(_)))
}

#[test]
fn one_line_of_an_older_commit_goes_back_wherever_it_is_now() {
    let f = open();
    let id = f.commit(
        "a.txt",
        LINES.replace("3\n", "three\n").replace("9", "nine"),
    );
    f.commit("a.txt", format!("0\n0\n{}", f.read("a.txt")));
    // Not committed: it stays.
    f.write("a.txt", f.read("a.txt").replace("12\n", "twelve\n"));
    let third = |line: &DiffLine| ["3", "three"].contains(&line.content.as_str());
    let (path, text) = f.ready(&id, "a.txt", third);
    assert_eq!(path, "a.txt");
    let expected = LINES.replace('9', "nine").replace("12", "twelve");
    assert_eq!(text, format!("0\n0\n{expected}"));
}

#[test]
fn an_added_line_goes_away_without_its_removed_neighbour() {
    let f = open();
    let id = f.commit("a.txt", LINES.replace("3\n", "three\n"));
    let added = |line: &DiffLine| line.kind == LineKind::Added;
    let (_, text) = f.ready(&id, "a.txt", added);
    assert_eq!(text, LINES.replace("3\n", ""));
}

#[test]
fn lines_changed_since_are_refused_and_lines_already_back_are_told() {
    let f = open();
    let id = f.commit("a.txt", LINES.replace("3\n", "three\n"));
    f.write("a.txt", LINES.replace("3\n", "trois\n"));
    let path = "a.txt".to_owned();
    let changed = RevertedLines::Changed { path: path.clone() };
    assert_eq!(f.ask(&id, "a.txt", all).unwrap(), changed);
    f.write("a.txt", LINES);
    let already = RevertedLines::Already { path };
    assert_eq!(f.ask(&id, "a.txt", all).unwrap(), already);
}

#[test]
fn a_renamed_file_is_found_and_a_deleted_one_is_gone() {
    let f = open();
    let id = f.commit("a.txt", LINES.replace("3\n", "three\n"));
    git(&f.repo, &["mv", "a.txt", "b.txt"]);
    f.commit_all();
    assert_eq!(
        f.ready(&id, "a.txt", all),
        ("b.txt".to_owned(), LINES.to_owned())
    );
    git(&f.repo, &["rm", "-q", "b.txt"]);
    f.commit_all();
    assert_eq!(f.ask(&id, "a.txt", all).unwrap(), RevertedLines::Gone);
}

#[test]
fn the_line_endings_on_disk_stay() {
    let f = open();
    let id = f.commit("a.txt", LINES.replace("3\n", "three\n"));
    git(&f.repo, &["config", "core.autocrlf", "true"]);
    let on_disk = |text: String| text.replace('\n', "\r\n");
    f.write("a.txt", on_disk(f.read("a.txt")));
    let (_, text) = f.ready(&id, "a.txt", all);
    assert_eq!(text, on_disk(LINES.to_owned()));
}

#[test]
fn a_last_line_without_newline_never_lands_in_the_middle() {
    let f = open();
    f.commit("a.txt", "1\n2");
    let id = f.commit("a.txt", "1\ntwo\n");
    assert_eq!(f.ready(&id, "a.txt", all).1, "1\n2");
    let removed = |line: &DiffLine| line.kind == LineKind::Removed;
    assert!(is_whole_only(f.ask(&id, "a.txt", removed)));
}

#[test]
fn what_is_not_text_line_by_line_is_taken_whole() {
    let f = open();
    let binary = f.commit("b.bin", b"\0\x01");
    assert!(is_whole_only(f.ask(&binary, "b.bin", all)));
    std::fs::remove_file(f.repo.join("a.txt")).unwrap();
    let deleted = f.commit_all();
    assert!(is_whole_only(f.ask(&deleted, "a.txt", all)));
}

#[test]
fn a_file_in_conflict_is_left_alone() {
    let f = open();
    let id = f.commit("a.txt", LINES.replace("3\n", "three\n"));
    git(&f.repo, &["switch", "-q", "-c", "other"]);
    f.commit("a.txt", f.read("a.txt").replace("9", "nine"));
    git(&f.repo, &["switch", "-q", "main"]);
    f.commit("a.txt", f.read("a.txt").replace("9", "neuf"));
    let merge = std::process::Command::new("git")
        .current_dir(&f.repo)
        .args(["-c", "user.name=D", "-c", "user.email=d@example.test"])
        .args(["merge", "-q", "other"])
        .output();
    assert!(!merge.unwrap().status.success());
    assert!(is_whole_only(f.ask(&id, "a.txt", all)));
}

#[test]
fn reverted_lines_are_written_unstaged_and_can_be_brought_back() {
    let f = open();
    let changed = LINES.replace("3\n", "three\n");
    let id = f.commit("a.txt", &changed);
    let Ok(RevertedLines::Ready { path, content }) = f.ask(&id, "a.txt", all) else {
        panic!("not ready");
    };
    let action = GitAction::RevertLines {
        path,
        content,
        part: DiscardedPart::Hunk,
    };
    let runner = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: f.repo.clone(),
    };
    let kept = runner.run_keeping(&action, &AtomicBool::new(false));
    let files = kept.unwrap().discarded;
    assert_eq!(f.read("a.txt"), LINES);
    assert_eq!(git(&f.repo, &["status", "--porcelain"]), " M a.txt");
    runner.run(&GitAction::BringBack { files }).unwrap();
    assert_eq!(f.read("a.txt"), changed);
}
