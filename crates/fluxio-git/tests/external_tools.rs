mod common;

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{ChangeArea, CommitId, DiffSource};
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem, MergeMode};
use fluxio_git::external_tools::{Closed, Tool};
#[cfg(unix)]
use fluxio_git::identity::UserConfig;
use fluxio_git::programs::TerminalEnv;

/// Writes what it is given to show, one side after the other.
const SHOW: &str = r#"cat "$LOCAL" "$REMOTE" > "$SEEN""#;

struct Repo {
    dir: tempfile::TempDir,
}

impl Repo {
    /// One commit with two files.
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir(repo.path()).unwrap();
        git(&repo.path(), &["init", "-q", "-b", "main"]);
        git(&repo.path(), &["config", "user.name", "Dana"]);
        git(&repo.path(), &["config", "user.email", "dana@example.test"]);
        repo.write("a.txt", "one\n");
        repo.write("gone.txt", "gone\n");
        repo.commit("First");
        repo
    }

    /// `a.txt` and `gone.txt` in conflict, the latter deleted on one side.
    fn in_conflict() -> Self {
        let repo = Self::new();
        git(&repo.path(), &["switch", "-q", "-c", "other"]);
        repo.write("a.txt", "theirs\n");
        repo.write("gone.txt", "changed\n");
        repo.commit("Theirs");
        git(&repo.path(), &["switch", "-q", "main"]);
        repo.write("a.txt", "ours\n");
        std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
        repo.commit("Ours");
        let merge = repo.git().run(&GitAction::Merge {
            commit: CommitId::new(git(&repo.path(), &["rev-parse", "other"]).trim()),
            mode: MergeMode::default(),
            message: "Join".to_owned(),
        });
        assert!(merge.unwrap_err().message.contains("CONFLICT"));
        repo
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path().join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path().join(name)).unwrap()
    }

    fn commit(&self, message: &str) -> CommitId {
        git(&self.path(), &["add", "-A"]);
        git(&self.path(), &["commit", "-q", "-m", message]);
        CommitId::new(git(&self.path(), &["rev-parse", "HEAD"]).trim())
    }

    fn git(&self) -> Git {
        Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.path(),
        }
    }

    /// A tool that runs this line of shell; `$SEEN` is a file next to the repository.
    fn tool(&self, line: &str) -> Tool {
        let seen = self.dir.path().join("seen").display().to_string();
        let line = line.replace("$SEEN", &seen.replace('\\', "/"));
        for kind in ["difftool", "mergetool"] {
            git(
                &self.path(),
                &["config", &format!("{kind}.fake.cmd"), &line],
            );
        }
        Tool {
            key: "fake".to_owned(),
            program: None,
        }
    }

    /// What the tool is given to show of a file.
    fn shown(&self, source: DiffSource, paths: &[&str]) -> String {
        let paths: Vec<_> = paths.iter().map(|path| (*path).to_owned()).collect();
        let (tool, never) = (self.tool(SHOW), AtomicBool::new(false));
        self.git()
            .open_diff(&tool, &source, &paths, &never)
            .unwrap();
        std::fs::read_to_string(self.dir.path().join("seen")).unwrap_or_default()
    }

    fn merge(&self, line: &str) -> Result<Closed, GitFailure> {
        let (tool, never) = (self.tool(line), AtomicBool::new(false));
        self.git().open_merge(&tool, "a.txt", &never)
    }

    fn status(&self) -> String {
        git(&self.path(), &["status", "--short", "--", "a.txt"])
    }
}

#[test]
fn a_tool_shows_a_file_as_the_diff_that_is_open() {
    let repo = Repo::new();
    let first = CommitId::new(git(&repo.path(), &["rev-parse", "HEAD"]).trim());
    assert_eq!(
        repo.shown(DiffSource::Commit(first.clone()), &["a.txt"]),
        "one\n"
    );
    repo.write("a.txt", "two\n");
    let second = repo.commit("Second");
    let commit = DiffSource::Commit(second.clone());
    assert_eq!(repo.shown(commit, &["a.txt"]), "one\ntwo\n");
    let back = DiffSource::Between(second.clone(), first.clone());
    assert_eq!(repo.shown(back, &["a.txt"]), "two\none\n");

    repo.write("a.txt", "three\n");
    git(&repo.path(), &["add", "a.txt"]);
    repo.write("a.txt", "four\n");
    repo.write("new.txt", "new\n");
    let staged = DiffSource::Working(ChangeArea::Staged);
    assert_eq!(repo.shown(staged, &["a.txt"]), "two\nthree\n");
    let unstaged = DiffSource::Working(ChangeArea::Unstaged);
    assert_eq!(repo.shown(unstaged.clone(), &["a.txt"]), "three\nfour\n");
    assert_eq!(repo.shown(unstaged, &["new.txt"]), "new\n");
    let now = |backwards| DiffSource::Now {
        from: first.clone(),
        backwards,
    };
    assert_eq!(repo.shown(now(false), &["a.txt"]), "one\nfour\n");
    assert_eq!(repo.shown(now(true), &["a.txt"]), "four\none\n");
    // The new file is still unknown to the index of the user.
    let status = git(&repo.path(), &["status", "--short"]);
    assert_eq!(status.trim(), "MM a.txt\n?? new.txt");
}

#[test]
fn a_tool_shows_a_renamed_file_and_the_new_file_of_a_stash() {
    let repo = Repo::new();
    git(&repo.path(), &["mv", "a.txt", "b.txt"]);
    let renamed = DiffSource::Commit(repo.commit("Rename"));
    assert_eq!(repo.shown(renamed, &["b.txt", "a.txt"]), "one\none\n");
    repo.write("b.txt", "two\n");
    repo.write("new.txt", "new\n");
    git(
        &repo.path(),
        &["stash", "push", "-q", "--include-untracked"],
    );
    let stash = CommitId::new(git(&repo.path(), &["rev-parse", "stash@{0}"]).trim());
    let stash = DiffSource::Commit(stash);
    assert_eq!(repo.shown(stash.clone(), &["b.txt"]), "one\ntwo\n");
    assert_eq!(repo.shown(stash, &["new.txt"]), "new\n");
}

#[test]
fn a_result_without_marks_is_staged() {
    let repo = Repo::in_conflict();
    let closed = repo.merge(r#"sleep 1.1; echo both > "$MERGED""#).unwrap();
    assert_eq!(closed, Closed::Resolved);
    assert_eq!(repo.read("a.txt"), "both\n");
    assert_eq!(repo.status().trim(), "M  a.txt");
    assert!(!repo.path().join("a.txt.orig").exists());
}

#[test]
fn a_result_with_marks_stays_in_conflict() {
    let repo = Repo::in_conflict();
    // Git alone would stage it.
    let closed = repo.merge(r#"sleep 1.1; echo more >> "$MERGED""#).unwrap();
    assert_eq!(closed, Closed::StillMarked);
    assert!(repo.read("a.txt").ends_with("more\n"));
    assert_eq!(repo.status().trim(), "UU a.txt");
}

#[test]
fn a_tool_closed_without_saving_changes_nothing() {
    let repo = Repo::in_conflict();
    let before = repo.read("a.txt");
    assert_eq!(repo.merge("true").unwrap(), Closed::Unchanged);
    git(
        &repo.path(),
        &["config", "mergetool.fake.trustExitCode", "true"],
    );
    assert_eq!(repo.merge("true").unwrap(), Closed::Unchanged);
    assert_eq!(repo.merge("false").unwrap(), Closed::Unchanged);
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(repo.status().trim(), "UU a.txt");
}

#[test]
fn a_conflict_ended_while_the_tool_was_open_is_left_alone() {
    let repo = Repo::in_conflict();
    let line = r#"unset GIT_INDEX_FILE; git merge --abort; sleep 1.1; echo late > "$MERGED""#;
    assert_eq!(repo.merge(line).unwrap(), Closed::Elsewhere);
    assert_eq!(repo.status().trim(), "M a.txt");
}

#[test]
fn a_file_deleted_on_one_side_is_not_for_a_tool() {
    let repo = Repo::in_conflict();
    let (tool, never) = (repo.tool("true"), AtomicBool::new(false));
    let refused = repo.git().open_merge(&tool, "gone.txt", &never);
    let problem = refused.unwrap_err().problem;
    assert_eq!(problem, Some(GitProblem::NotForMergeTool));
}

#[test]
fn a_tool_that_is_gone_says_so() {
    let repo = Repo::in_conflict();
    let tool = Tool {
        key: "meld".to_owned(),
        program: Some(repo.dir.path().join("nowhere/meld")),
    };
    let never = AtomicBool::new(false);
    let merge = repo.git().open_merge(&tool, "a.txt", &never);
    assert!(merge.unwrap_err().message.contains("not available"));
    let (staged, paths) = (
        DiffSource::Commit(CommitId::new("main")),
        ["a.txt".to_owned()],
    );
    let diff = repo.git().open_diff(&tool, &staged, &paths, &never);
    assert!(diff.unwrap_err().message.contains("not available"));
}

#[cfg(unix)]
#[test]
fn a_known_tool_is_started_where_it_was_found() {
    let repo = Repo::new();
    repo.write("a.txt", "two\n");
    let place = repo.dir.path().join("Some App");
    std::fs::create_dir(&place).unwrap();
    let (program, seen) = (place.join("meld"), repo.dir.path().join("seen"));
    let text = format!("cat \"$1\" \"$2\" > '{}'\n", seen.display());
    fluxio_testkit::write_script(&program, &text);
    let tool = Tool {
        key: "meld".to_owned(),
        program: Some(program),
    };
    let (source, paths) = (
        DiffSource::Working(ChangeArea::Unstaged),
        ["a.txt".to_owned()],
    );
    let never = AtomicBool::new(false);
    repo.git()
        .open_diff(&tool, &source, &paths, &never)
        .unwrap();
    assert_eq!(std::fs::read_to_string(seen).unwrap(), "one\ntwo\n");
}

#[cfg(unix)]
/// The settings of a user, in a file of their own.
fn config(folder: &Path, text: &str) -> UserConfig {
    let script = folder.join("git");
    std::fs::write(folder.join("settings"), text).unwrap();
    let settings = folder.join("settings");
    let line = format!(
        "GIT_CONFIG_GLOBAL='{}' exec git \"$@\"\n",
        settings.display()
    );
    fluxio_testkit::write_script(&script, &line);
    UserConfig {
        program: script,
        env: TerminalEnv::default(),
    }
}

#[cfg(unix)]
#[test]
fn the_tool_of_the_settings_of_git_is_known() {
    let folder = tempfile::tempdir().unwrap();
    let named = |text| {
        let tools = config(folder.path(), text).tools();
        [tools.diff, tools.merge].map(Option::unwrap_or_default)
    };
    assert_eq!(named(""), ["", ""]);
    assert_eq!(named("[merge]\n\ttool = meld\n"), ["meld", "meld"]);
    let both = "[diff]\n\ttool = vimdiff\n\tguitool = kdiff3\n[merge]\n\ttool = vimdiff2\n";
    assert_eq!(named(both), ["kdiff3", ""]);
}
