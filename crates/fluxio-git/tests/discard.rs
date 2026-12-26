//! Discarding changes, and bringing them back.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_core::WithoutLines;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::discard::{Discarded, DiscardedPart};
use fluxio_git::programs::TerminalEnv;
use fluxio_testkit::git;

const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
}

/// A repository with "a.txt", of nine lines, and "sub/b.txt".
fn open() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), LINES).unwrap();
    std::fs::write(repo.join("sub/b.txt"), "b\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    Fixture { _dir: dir, repo }
}

impl Fixture {
    fn git(&self) -> Git {
        Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.repo.clone(),
        }
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        std::fs::write(self.repo.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> Option<String> {
        let bytes = std::fs::read(self.repo.join(name)).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn discard(&self, changed: &[&str], new: &[&str]) -> Vec<Discarded> {
        self.discard_but(changed, new, &[])
    }

    fn discard_but(&self, changed: &[&str], new: &[&str], unkept: &[&str]) -> Vec<Discarded> {
        let paths = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        let action = GitAction::Discard {
            changed: paths(changed),
            new: paths(new),
            unkept: paths(unkept),
        };
        let kept = self.git().run_keeping(&action, &AtomicBool::new(false));
        kept.unwrap().discarded
    }

    fn bring_back(&self, files: Vec<Discarded>) -> Result<(), Option<GitProblem>> {
        let done = self.git().run(&GitAction::BringBack { files });
        done.map_err(|failure| failure.problem)
    }

    fn status(&self) -> String {
        git(&self.repo, &["status", "--porcelain", "-uall"])
    }
}

/// Files Fluxio writes beside the ones it brings back, in the folder and in `.git`.
fn leftovers(folder: &Path) -> usize {
    let files = std::fs::read_dir(folder).unwrap().flatten();
    let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
    names.filter(|name| name.contains("fluxio-back")).count()
}

#[test]
fn everything_discarded_comes_back_as_it_was() {
    let f = open();
    f.write("a.txt", LINES.replace("5", "five\r"));
    std::fs::remove_file(f.repo.join("sub/b.txt")).unwrap();
    std::fs::create_dir_all(f.repo.join("new/deep")).unwrap();
    f.write("new/deep/c.bin", b"\0\x01\xff no newline");
    f.write("\u{e9} [x].txt", "");
    let before = f.status();
    let new = ["new/deep/c.bin", "\u{e9} [x].txt"];
    let kept = f.discard(&["a.txt", "sub/b.txt"], &new);
    assert_eq!(kept.len(), 4);
    assert_eq!(f.status(), "");
    f.bring_back(kept).unwrap();
    assert_eq!(f.status(), before);
    assert!(f.read("a.txt").unwrap().contains("five\r\n"));
    let bytes = std::fs::read(f.repo.join("new/deep/c.bin")).unwrap();
    assert_eq!(bytes, b"\0\x01\xff no newline");
    assert_eq!(f.read("sub/b.txt"), None);
    assert_eq!(leftovers(&f.repo) + leftovers(&f.repo.join(".git")), 0);
}

#[test]
fn what_is_staged_stays() {
    let f = open();
    f.write("a.txt", "staged\n");
    git(&f.repo, &["add", "a.txt"]);
    f.write("a.txt", "more\n");
    let kept = f.discard(&["a.txt"], &[]);
    assert_eq!(f.read("a.txt").unwrap(), "staged\n");
    f.bring_back(kept).unwrap();
    assert_eq!(f.read("a.txt").unwrap(), "more\n");
    assert_eq!(f.status(), "MM a.txt");
}

#[test]
fn changes_made_since_elsewhere_in_the_file_stay() {
    let f = open();
    f.write("a.txt", LINES.replace('2', "two"));
    let kept = f.discard(&["a.txt"], &[]);
    f.write("a.txt", LINES.replace('8', "eight"));
    f.bring_back(kept).unwrap();
    let both = LINES.replace('2', "two").replace('8', "eight");
    assert_eq!(f.read("a.txt").unwrap(), both);
    assert_eq!(leftovers(&f.repo.join(".git")), 0);
}

#[test]
fn the_same_lines_changed_since_bring_nothing_back_in_any_file() {
    let f = open();
    f.write("a.txt", LINES.replace('2', "two"));
    f.write("new.txt", "new\n");
    let kept = f.discard(&["a.txt"], &["new.txt"]);
    let since = LINES.replace('2', "deux");
    f.write("a.txt", &since);
    let refused = GitProblem::DiscardedSince(vec!["a.txt".into()]);
    assert_eq!(f.bring_back(kept.clone()), Err(Some(refused)));
    assert_eq!(f.read("a.txt").unwrap(), since);
    assert_eq!(f.read("new.txt"), None);
    let shown = f.git().show_discarded(&kept[..1]);
    let [(path, lines)] = shown.as_slice() else {
        panic!("{shown:?}");
    };
    assert_eq!(path, "a.txt");
    assert!(lines.contains("-2\n+two\n"), "{lines}");
}

#[test]
fn a_name_taken_since_is_not_written_over() {
    let f = open();
    for name in ["new.txt", "sub/new.txt"] {
        f.write(name, "mine\n");
    }
    let kept = f.discard(&[], &["new.txt", "sub/new.txt"]);
    f.write("new.txt", "other\n");
    std::fs::remove_dir_all(f.repo.join("sub")).unwrap();
    f.write("sub", "a file\n");
    let taken = vec!["new.txt".into(), "sub/new.txt".into()];
    let refused = Err(Some(GitProblem::DiscardedSince(taken)));
    assert_eq!(f.bring_back(kept), refused);
    assert_eq!(f.read("new.txt").unwrap(), "other\n");
    assert_eq!(f.read("sub").unwrap(), "a file\n");
}

#[test]
fn a_file_already_as_it_was_is_no_obstacle() {
    let f = open();
    f.write("new.txt", "mine\n");
    let kept = f.discard(&[], &["new.txt"]);
    f.write("new.txt", "mine\n");
    f.bring_back(kept).unwrap();
    assert_eq!(f.read("new.txt").unwrap(), "mine\n");
}

#[test]
fn a_file_too_large_is_only_discarded() {
    let f = open();
    f.write("large.bin", "large\n");
    f.write("small.txt", "small\n");
    let kept = f.discard_but(&[], &["large.bin", "small.txt"], &["large.bin"]);
    let names: Vec<_> = kept.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(names, ["small.txt"]);
    assert_eq!(f.status(), "");
}

#[test]
fn a_discard_that_fails_halfway_discards_nothing() {
    let f = open();
    f.write("a.txt", "changed\n");
    // Git refuses the name of a file it does not know.
    let action = GitAction::Discard {
        changed: vec!["a.txt".into(), "unknown.txt".into()],
        new: Vec::new(),
        unkept: Vec::new(),
    };
    let done = f.git().run_keeping(&action, &AtomicBool::new(false));
    assert!(done.is_err());
    assert_eq!(f.read("a.txt").unwrap(), "changed\n");
}

#[cfg(unix)]
#[test]
fn links_and_rights_come_back_too() {
    use std::os::unix::fs::PermissionsExt;
    let f = open();
    f.write("tool.sh", "echo\n");
    let tool = f.repo.join("tool.sh");
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("a.txt", f.repo.join("link")).unwrap();
    let kept = f.discard(&[], &["tool.sh", "link"]);
    f.bring_back(kept).unwrap();
    let mode = tool.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    let target = std::fs::read_link(f.repo.join("link")).unwrap();
    assert_eq!(target, Path::new("a.txt"));
}

#[test]
fn line_endings_changed_by_git_come_back_as_they_were() {
    let f = open();
    git(&f.repo, &["config", "core.autocrlf", "true"]);
    let mixed = LINES.replace("3\n", "three\r\n");
    f.write("a.txt", &mixed);
    let kept = f.discard(&["a.txt"], &[]);
    f.bring_back(kept).unwrap();
    assert_eq!(f.read("a.txt").unwrap(), mixed);
}

#[test]
fn discarded_lines_come_back_beside_what_was_written_since() {
    let f = open();
    let edited = LINES.replace('2', "two").replace('8', "eight");
    f.write("a.txt", &edited);
    let discard = |f: &Fixture| {
        let action = GitAction::DiscardLines {
            path: "a.txt".into(),
            content: WithoutLines {
                before: edited.clone().into_bytes(),
                after: LINES.replace('8', "eight").into_bytes(),
            },
            part: DiscardedPart::Hunk,
        };
        f.git().run_keeping(&action, &AtomicBool::new(false))
    };
    let kept = discard(&f).unwrap().discarded;
    assert_eq!(f.read("a.txt").unwrap(), LINES.replace('8', "eight"));
    f.write("a.txt", LINES.replace('8', "huit"));
    f.bring_back(kept).unwrap();
    let both = LINES.replace('2', "two").replace('8', "huit");
    assert_eq!(f.read("a.txt").unwrap(), both);
    // The lines to discard were chosen in another version of the file.
    let refused = discard(&f).unwrap_err().problem;
    assert_eq!(refused, Some(GitProblem::WrittenMeanwhile));
    assert_eq!(f.read("a.txt").unwrap(), both);
}
