//! Filters the user set up for all repositories, such as git-lfs, run from an app that was not given
//! the search path of the terminal.

// Windows gives every application the search path of the user.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::Command;

use common::git;
use fluxio_core::{ChangeArea, ChangeStatus, LineKind, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::programs::TerminalEnv;

/// Folder of the test, for the process that has the settings of the user.
const FOLDER: &str = "FLUXIO_TEST_FILTERS";

/// Runs `test` again in a process of its own, where all repositories have the filter `upper`:
/// settings are read from the environment, which a test cannot change for itself.
fn with_user_filter(test: &str, check: impl FnOnce(&Path)) {
    if let Some(folder) = std::env::var_os(FOLDER) {
        return check(Path::new(&folder));
    }
    let dir = tempfile::tempdir().unwrap();
    // `%f` and a quote, which mean something in a command.
    let programs = dir.path().join("it's 100%fine");
    std::fs::create_dir(&programs).unwrap();
    fluxio_testkit::program(&programs.join("fluxio-upper"), "tr a-z A-Z");
    let settings = "[filter \"upper\"]\n\tclean = fluxio-upper\n\trequired = true\n";
    std::fs::write(dir.path().join("settings"), settings).unwrap();
    let repo = dir.path().join("repo");
    make_repository(&repo, "one\nthree\n");
    make_repository(&dir.path().join("library"), "");
    add_submodule(&repo, &dir.path().join("library"));
    let output = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture"])
        .env(FOLDER, dir.path())
        .env("GIT_CONFIG_GLOBAL", dir.path().join("settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

/// A repository that stored `a.txt` in capitals, with `content` in the file since.
fn make_repository(root: &Path, content: &str) {
    std::fs::create_dir(root).unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "ONE\nTWO\n").unwrap();
    git(root, &["add", "a.txt"]);
    git(root, &["commit", "-q", "-m", "base"]);
    filter_texts(&root.join(".git"));
    std::fs::write(root.join("a.txt"), content).unwrap();
}

fn filter_texts(git_dir: &Path) {
    std::fs::create_dir_all(git_dir.join("info")).unwrap();
    std::fs::write(git_dir.join("info/attributes"), "*.txt filter=upper\n").unwrap();
}

/// Adds the submodule `lib`, whose file says the same as its commit once filtered.
fn add_submodule(root: &Path, library: &Path) {
    let url = library.to_str().unwrap();
    let allow = "protocol.file.allow=always";
    git(root, &["-c", allow, "submodule", "add", "-q", url, "lib"]);
    git(root, &["commit", "-q", "-m", "Add lib"]);
    filter_texts(&root.join(".git/modules/lib"));
    std::fs::write(root.join("lib/a.txt"), "one\ntwo\n").unwrap();
}

fn open(folder: &Path) -> GixRepository {
    let repo = GixRepository::open(&folder.join("repo")).unwrap();
    let own = std::env::var_os("PATH").unwrap();
    let folders = std::env::split_paths(&own).chain([folder.join("it's 100%fine")]);
    repo.with_terminal_env(TerminalEnv {
        path: Some(std::env::join_paths(folders).unwrap()),
        ..Default::default()
    })
}

#[test]
fn a_filter_found_only_by_the_terminal_runs() {
    let test = "a_filter_found_only_by_the_terminal_runs";
    with_user_filter(test, |folder| {
        let repo = open(folder);
        let changes = repo.working_changes().unwrap();
        let files: Vec<_> = changes
            .unstaged
            .iter()
            .map(|c| (&*c.path, c.status))
            .collect();
        assert_eq!(files, [("a.txt", ChangeStatus::Modified)]);
        let diff = repo
            .working_file_diff(ChangeArea::Unstaged, "a.txt")
            .unwrap();
        let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
        let changed: Vec<_> = lines
            .filter(|line| line.kind != LineKind::Context)
            .map(|line| line.content.as_str())
            .collect();
        assert_eq!(changed, ["TWO", "THREE"]);
    });
}

#[test]
fn a_filter_found_only_by_the_terminal_runs_in_submodules() {
    let test = "a_filter_found_only_by_the_terminal_runs_in_submodules";
    with_user_filter(test, |folder| {
        let submodules = open(folder).submodules().unwrap();
        assert!(!submodules[0].modified);
        std::fs::write(folder.join("repo/lib/a.txt"), "other\n").unwrap();
        let submodules = open(folder).submodules().unwrap();
        assert!(submodules[0].modified);
    });
}
