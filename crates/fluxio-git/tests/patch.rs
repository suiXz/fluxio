mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{ChangeArea, CommitId, DiffSource};
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::patch::{PatchOf, PatchTo};
use fluxio_git::programs::TerminalEnv;

struct Repo(tempfile::TempDir);

impl Repo {
    fn new() -> Self {
        let repo = Self(tempfile::tempdir().unwrap());
        git(repo.path(), &["init", "-q", "-b", "main"]);
        // Settings that would make a patch nobody can apply.
        for (key, value) in [
            ("diff.noprefix", "true"),
            ("diff.context", "0"),
            ("diff.submodule", "log"),
            ("color.ui", "always"),
            ("format.signOff", "true"),
            ("format.numbered", "true"),
        ] {
            git(repo.path(), &["config", key, value]);
        }
        repo.write("a.txt", "one\ntwo\nthree\n");
        repo.write("image.bin", "\0old");
        repo.commit("First");
        repo
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path().join(name), text).unwrap();
    }

    fn commit(&self, message: &str) -> CommitId {
        git(self.path(), &["add", "-A"]);
        git(self.path(), &["commit", "-q", "-m", message]);
        self.head()
    }

    fn head(&self) -> CommitId {
        CommitId::new(git(self.path(), &["rev-parse", "HEAD"]).trim())
    }

    fn git(&self) -> Git {
        Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.path().to_owned(),
        }
    }

    fn export(&self, what: PatchOf, to: PatchTo) -> Result<Option<String>, Option<GitProblem>> {
        let action = GitAction::ExportPatch { what, to };
        let done = self.git().run_keeping(&action, &AtomicBool::new(false));
        done.map(|kept| kept.patch)
            .map_err(|failure| failure.problem)
    }

    /// The patch, tried on a fresh copy of `at`: the files are then the ones of this repository.
    fn applies(&self, what: PatchOf, at: &str, command: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.patch");
        self.export(what, PatchTo::File(file.clone())).unwrap();
        let copy = dir.path().join("copy");
        let from = self.path().to_str().unwrap();
        git(dir.path(), &["clone", "-q", from, copy.to_str().unwrap()]);
        git(&copy, &["checkout", "-q", "--detach", at]);
        let config = ["-c", "user.name=Zoe", "-c", "user.email=zoe@example.test"];
        let file = [file.to_str().unwrap()];
        git(&copy, &[&config, command, &file].concat());
        dir
    }
}

fn read(dir: &tempfile::TempDir, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.path().join("copy").join(name)).ok()
}

#[test]
fn commits_keep_their_message_and_their_images() {
    let repo = Repo::new();
    repo.write("image.bin", "\0new");
    let first = repo.commit("Change the image\n\nIn a better way.");
    repo.write("a.txt", "one\n2\nthree\n");
    let second = repo.commit("Change the text");
    let what = PatchOf::Commits(vec![first, second]);
    let copy = repo.applies(what, "HEAD~2", &["am", "-q"]);
    assert_eq!(read(&copy, "image.bin").unwrap(), "\0new");
    assert_eq!(read(&copy, "a.txt").unwrap(), "one\n2\nthree\n");
    let log = |dir: &Path| git(dir, &["log", "-2", "--format=%an %ae %ad%n%B"]);
    assert_eq!(log(&copy.path().join("copy")), log(repo.path()));
}

#[test]
fn each_commit_can_have_its_own_file() {
    let repo = Repo::new();
    let first = repo.head();
    repo.write("a.txt", "1\n");
    let second = repo.commit("Second one");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("0002-Second-one.patch"), "mine").unwrap();
    let to = PatchTo::Folder(dir.path().to_owned());
    repo.export(PatchOf::Commits(vec![first, second]), to)
        .unwrap();
    let files = std::fs::read_dir(dir.path()).unwrap();
    let mut files: Vec<_> = files
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "0001-First.patch",
            "0002-Second-one (2).patch",
            "0002-Second-one.patch"
        ]
    );
    let kept = std::fs::read_to_string(dir.path().join("0002-Second-one.patch"));
    assert_eq!(kept.unwrap(), "mine");
}

#[test]
fn what_is_not_committed_goes_with_its_new_files_and_leaves_the_index_alone() {
    let repo = Repo::new();
    repo.write("a.txt", "one\n2\nthree\n");
    git(repo.path(), &["add", "a.txt"]);
    repo.write("a.txt", "one\n2\n3\n");
    repo.write("new [1].txt", "new\n");
    let index = std::fs::read(repo.path().join(".git/index")).unwrap();

    let all = PatchOf::Uncommitted { paths: Vec::new() };
    let copy = repo.applies(all, "HEAD", &["apply"]);
    assert_eq!(read(&copy, "a.txt").unwrap(), "one\n2\n3\n");
    assert_eq!(read(&copy, "new [1].txt").unwrap(), "new\n");

    let area = |area, paths: &[&str]| PatchOf::Files {
        source: DiffSource::Working(area),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    };
    let staged = repo.applies(area(ChangeArea::Staged, &[]), "HEAD", &["apply"]);
    assert_eq!(read(&staged, "a.txt").unwrap(), "one\n2\nthree\n");
    assert_eq!(read(&staged, "new [1].txt"), None);

    let new = area(ChangeArea::Unstaged, &["new [1].txt"]);
    let new = repo.export(new, PatchTo::Clipboard).unwrap().unwrap();
    assert!(new.contains("+new") && !new.contains("a.txt"), "{new}");
    assert_eq!(
        std::fs::read(repo.path().join(".git/index")).unwrap(),
        index
    );
}

#[test]
fn a_first_commit_that_is_still_to_come_can_be_exported() {
    let repo = Repo(tempfile::tempdir().unwrap());
    git(repo.path(), &["init", "-q"]);
    repo.write("a.txt", "a\n");
    let all = PatchOf::Uncommitted { paths: Vec::new() };
    let patch = repo.export(all, PatchTo::Clipboard).unwrap().unwrap();
    assert!(
        patch.contains("new file mode") && patch.contains("+a\n"),
        "{patch}"
    );
}

#[test]
fn a_comparison_goes_both_ways() {
    let repo = Repo::new();
    let first = repo.head();
    repo.write("a.txt", "one\n2\nthree\n");
    let second = repo.commit("Second");
    let files = |source| PatchOf::Files {
        source,
        paths: Vec::new(),
    };
    let between = files(DiffSource::Between(first.clone(), second));
    let copy = repo.applies(between, "HEAD~1", &["apply"]);
    assert_eq!(read(&copy, "a.txt").unwrap(), "one\n2\nthree\n");

    repo.write("a.txt", "one\n2\n3\n");
    let now = |backwards| {
        let from = first.clone();
        let source = DiffSource::Now { from, backwards };
        let patch = repo.export(files(source), PatchTo::Clipboard);
        patch.unwrap().unwrap()
    };
    assert!(now(false).contains("-three\n+2\n+3\n"));
    assert!(now(true).contains("+three\n"));
}

#[test]
fn a_stash_goes_with_its_new_files() {
    let repo = Repo::new();
    repo.write("a.txt", "one\n2\nthree\n");
    repo.write("new.txt", "new\n");
    git(repo.path(), &["stash", "push", "-q", "-u"]);
    let stash = CommitId::new(git(repo.path(), &["rev-parse", "stash"]).trim());
    let what = PatchOf::Files {
        source: DiffSource::Commit(stash),
        paths: Vec::new(),
    };
    let copy = repo.applies(what, "HEAD", &["apply"]);
    assert_eq!(read(&copy, "a.txt").unwrap(), "one\n2\nthree\n");
    assert_eq!(read(&copy, "new.txt").unwrap(), "new\n");
}

#[test]
fn what_cannot_be_exported_says_why() {
    let repo = Repo::new();
    std::fs::write(repo.path().join("a.txt"), b"caf\xe9\n").unwrap();
    let all = || PatchOf::Uncommitted { paths: Vec::new() };
    let problem = repo.export(all(), PatchTo::Clipboard).unwrap_err();
    assert_eq!(problem, Some(GitProblem::PatchNotText));
    repo.applies(all(), "HEAD", &["apply"]);

    repo.commit("Main");
    git(repo.path(), &["checkout", "-q", "-b", "other", "HEAD~1"]);
    repo.write("a.txt", "other\n");
    repo.commit("Other");
    let merge = std::process::Command::new("git")
        .current_dir(repo.path())
        .args(["-c", "user.name=Zoe", "-c", "user.email=zoe@example.test"])
        .args(["merge", "main"])
        .output();
    assert!(!merge.unwrap().status.success());
    let problem = repo.export(all(), PatchTo::Clipboard).unwrap_err();
    assert_eq!(problem, Some(GitProblem::PatchInConflict));
}
