mod common;

use std::path::Path;

use common::git;
use fluxio_core::{
    ChangeStatus, CommitId, DiffSource, LineKind, ReadError, RepositoryReader, WholeFile,
};
use fluxio_git::GixRepository;

struct Repo(tempfile::TempDir);

impl Repo {
    /// A repository with files of 9 lines committed, then one more commit that changes `late.txt`.
    fn new(names: &[&str]) -> (Self, CommitId) {
        let repo = Self(tempfile::tempdir().unwrap());
        git(repo.path(), &["init", "-q", "-b", "main"]);
        for name in names {
            repo.write(name, &lines(name));
        }
        repo.write("late.txt", "early\n");
        repo.commit();
        let first = CommitId::new(git(repo.path(), &["rev-parse", "HEAD"]).trim());
        repo.write("late.txt", "late\n");
        repo.commit();
        (repo, first)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path().join(name), text).unwrap();
    }

    fn commit(&self) {
        git(self.path(), &["add", "-A"]);
        git(self.path(), &["commit", "-q", "-m", "commit"]);
    }

    fn reader(&self) -> GixRepository {
        GixRepository::open(self.path()).unwrap()
    }

    /// Files that differ, as "M a.txt +1 -1", with the old name of the renamed ones.
    fn compared(&self, from: &CommitId, backwards: bool) -> Vec<String> {
        let changes = self.reader().compare_with_now(from, backwards).unwrap();
        let line = |change: &fluxio_core::FileChange| {
            let letter = match change.status {
                ChangeStatus::Added => "A".to_owned(),
                ChangeStatus::Deleted => "D".to_owned(),
                ChangeStatus::Modified => "M".to_owned(),
                ChangeStatus::Renamed => format!("R {}", change.old_path.as_ref().unwrap()),
                other => format!("{other:?}"),
            };
            let (path, more, less) = (&change.path, change.additions, change.deletions);
            format!("{letter} {path} +{more} -{less}")
        };
        changes.iter().map(line).collect()
    }
}

fn lines(name: &str) -> String {
    (1..=9).map(|i| format!("{name} {i}\n")).collect()
}

#[test]
fn a_commit_is_compared_with_the_disk_whatever_is_staged() {
    let (repo, first) = Repo::new(&["both.txt", "gone.txt", "staged.txt", "back.txt"]);
    repo.write("staged.txt", &(lines("staged.txt") + "more\n"));
    repo.write("both.txt", &(lines("both.txt") + "one\n"));
    repo.write("back.txt", "other\n");
    git(repo.path(), &["add", "-A"]);
    repo.write("both.txt", &(lines("both.txt") + "one\ntwo\n"));
    repo.write("back.txt", &lines("back.txt"));
    repo.write("new.txt", "new\n");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    assert_eq!(
        repo.compared(&first, false),
        [
            "M both.txt +2 -0",
            "D gone.txt +0 -9",
            "M late.txt +1 -1",
            "A new.txt +1 -0",
            "M staged.txt +1 -0",
        ]
    );
    assert_eq!(
        repo.compared(&first, true),
        [
            "M both.txt +0 -2",
            "A gone.txt +9 -0",
            "M late.txt +1 -1",
            "D new.txt +0 -1",
            "M staged.txt +0 -1",
        ]
    );
}

#[test]
fn a_file_renamed_then_changed_or_deleted_keeps_its_old_name() {
    let (repo, first) = Repo::new(&["a.txt", "b.txt"]);
    git(repo.path(), &["mv", "a.txt", "a2.txt"]);
    git(repo.path(), &["mv", "b.txt", "b2.txt"]);
    repo.write("a2.txt", &(lines("a.txt") + "more\n"));
    std::fs::remove_file(repo.path().join("b2.txt")).unwrap();
    assert_eq!(
        repo.compared(&first, false),
        ["R a.txt a2.txt +1 -0", "D b.txt +0 -9", "M late.txt +1 -1"]
    );
    assert_eq!(
        repo.compared(&first, true),
        ["R a2.txt a.txt +0 -1", "A b.txt +9 -0", "M late.txt +1 -1"]
    );
}

#[test]
fn a_file_out_of_the_index_but_still_there_did_not_change() {
    let (repo, first) = Repo::new(&["kept.txt", "changed.txt"]);
    git(
        repo.path(),
        &["rm", "-q", "--cached", "kept.txt", "changed.txt"],
    );
    repo.write("changed.txt", &(lines("changed.txt") + "more\n"));
    assert_eq!(
        repo.compared(&first, false),
        ["M changed.txt +1 -0", "M late.txt +1 -1"]
    );
}

#[test]
fn a_conflict_is_compared_as_it_is_on_disk() {
    let (repo, first) = Repo::new(&["a.txt"]);
    git(repo.path(), &["checkout", "-q", "-b", "other"]);
    repo.write("a.txt", &(lines("a.txt") + "theirs\n"));
    repo.commit();
    git(repo.path(), &["checkout", "-q", "main"]);
    repo.write("a.txt", &(lines("a.txt") + "ours\n"));
    repo.commit();
    let _ = std::process::Command::new("git")
        .current_dir(repo.path())
        .args(["-c", "user.name=Zoe", "-c", "user.email=zoe@example.test"])
        .args(["merge", "-q", "other"])
        .output();
    let compared = repo.compared(&first, false);
    assert_eq!(compared, ["M a.txt +5 -0", "M late.txt +1 -1"]);
}

#[test]
fn a_file_is_shown_from_the_commit_to_the_disk_and_back() {
    let (repo, first) = Repo::new(&[]);
    repo.write("late.txt", "now\n");
    let changed = |backwards| {
        let diff = repo.reader();
        let diff = diff.compare_with_now_file_diff(&first, backwards, "late.txt");
        let hunks = diff.unwrap().hunks;
        let lines = hunks.iter().flat_map(|hunk| &hunk.lines);
        let sign = |kind| match kind {
            LineKind::Added => '+',
            LineKind::Removed => '-',
            LineKind::Context => ' ',
        };
        lines
            .map(|line| format!("{}{}", sign(line.kind), line.content))
            .collect::<Vec<_>>()
    };
    assert_eq!(changed(false), ["-early", "+now"]);
    assert_eq!(changed(true), ["-now", "+early"]);

    let source = DiffSource::Now {
        from: first.clone(),
        backwards: true,
    };
    let versions = repo.reader().file_versions(&source, "late.txt").unwrap();
    assert_eq!(versions.old, Some(WholeFile::Here(b"now\n".to_vec())));
    assert_eq!(versions.new, Some(WholeFile::Here(b"early\n".to_vec())));

    repo.write("late.txt", "early\n");
    let same = repo.reader();
    let same = same.compare_with_now_file_diff(&first, false, "late.txt");
    assert!(matches!(same, Err(ReadError::FileUnchanged(_))));
}
