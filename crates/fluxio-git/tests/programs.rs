#![cfg(unix)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fluxio_git::programs::{GitProgram, check_program, find_programs, shell_path};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs")
        .join(name)
}

fn search_path(folders: &[&str]) -> Option<OsString> {
    let folders = folders.iter().map(|name| fixture(name));
    Some(std::env::join_paths(folders).unwrap())
}

fn program(folder: &str, version: &str) -> GitProgram {
    GitProgram {
        path: fixture(folder).join("git"),
        version: version.into(),
    }
}

#[test]
fn a_git_is_recognized_by_its_version() {
    let new = check_program(&fixture("new/git"));
    assert_eq!(new, Some(program("new", "2.56.0")));
    let old = check_program(&fixture("old/git"));
    assert_eq!(old, Some(program("old", "2.54.0 (Apple Git-157)")));
    for not_git in ["other/git", "missing/git", "new"] {
        assert_eq!(check_program(&fixture(not_git)), None, "{not_git}");
    }
}

#[test]
fn the_git_of_the_terminal_comes_first() {
    let standard = [fixture("old/git"), fixture("new/git")];
    let found = find_programs(search_path(&["missing", "other", "new"]), None, &standard);
    assert_eq!(
        found.programs,
        [
            program("new", "2.56.0"),
            program("old", "2.54.0 (Apple Git-157)")
        ]
    );
    assert_eq!(found.terminal, Some(fixture("new/git")));
}

#[test]
fn the_git_picked_by_hand_is_listed_too() {
    let picked = fixture("old/git");
    let found = find_programs(search_path(&["new"]), Some(&picked), &[]);
    assert_eq!(found.programs.len(), 2);
    assert_eq!(found.programs[1].path, picked);
}

#[test]
fn nothing_is_found_without_git() {
    let found = find_programs(None, None, &[fixture("missing/git")]);
    assert!(found.programs.is_empty());
    assert_eq!(found.terminal, None);
}

#[test]
fn one_git_reached_by_two_paths_is_listed_once() {
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("git");
    std::os::unix::fs::symlink(fixture("new/git"), &link).unwrap();
    let found = find_programs(Some(dir.path().into()), None, &[fixture("new/git")]);
    assert_eq!(found.programs.len(), 1);
    // The path of the terminal is kept: the file behind it changes at each update.
    assert_eq!(found.programs[0].path, link);
}

#[test]
fn the_search_path_is_read_among_what_the_profile_prints() {
    let path = shell_path(&fixture("shells/noisy"), Duration::from_secs(10));
    assert_eq!(path, Some("/from/profile:/usr/bin".into()));
}

#[test]
fn a_shell_that_never_answers_is_given_up() {
    let start = Instant::now();
    let path = shell_path(&fixture("shells/hangs"), Duration::from_millis(300));
    assert_eq!(path, None);
    assert!(start.elapsed() < Duration::from_secs(5));
}
