//! Giving files to Git LFS, checked with git itself.

mod common;

use std::path::Path;

use common::git;
use fluxio_core::RepositoryReader;
use fluxio_git::GixRepository;
use fluxio_git::lfs_track::{pattern, patterns, track, undo, untrack};
use fluxio_git::programs::{Lfs, TerminalEnv, find_programs};
use fluxio_git::rules::RuleScope;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    dir
}

fn is_given(root: &Path, path: &str) -> bool {
    let said = git(root, &["check-attr", "filter", "--", path]);
    said.trim_end().ends_with(": lfs")
}

#[test]
fn each_scope_gives_what_it_says() {
    let cases: [(RuleScope, &str, [bool; 4]); 3] = [
        (RuleScope::File, "art/a b.psd", [true, false, false, false]),
        (RuleScope::Extension, "*.psd", [true, true, true, false]),
        (RuleScope::Folder, "art/**", [true, true, false, false]),
    ];
    for (scope, expected, given) in cases {
        let dir = repository();
        let found = pattern(scope, "art/a b.psd").unwrap();
        assert_eq!(found, expected);
        track(dir.path(), &found).unwrap();
        let paths = ["art/a b.psd", "art/sub/c.psd", "c.psd", "notes.txt"];
        assert_eq!(paths.map(|path| is_given(dir.path(), path)), given);
        assert_eq!(patterns(dir.path()).unwrap()[0].pattern, expected);
    }
}

#[test]
fn a_name_is_never_read_as_a_pattern() {
    for name in ["#a.psd", "!a.psd", "a[1].psd", "a.psd"] {
        let dir = repository();
        track(dir.path(), &pattern(RuleScope::File, name).unwrap()).unwrap();
        assert!(is_given(dir.path(), name), "{name}");
        assert!(!is_given(dir.path(), &format!("sub/{name}")), "{name}");
    }
}

#[test]
fn the_patterns_say_what_they_hold() {
    let dir = repository();
    let root = dir.path();
    write(
        root,
        ".gitattributes",
        "*.txt text\n\n# art\n*.psd filter=lfs -text\n",
    );
    write(root, "art/.gitattributes", "/*.mov filter=lfs diff=lfs\n");
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 5000\n";
    write(root, "a.psd", pointer);
    write(root, "art/b.psd", "whole");
    write(root, "art/c.mov", pointer);
    git(root, &["-c", "filter.lfs.required=false", "add", "-A"]);
    let found = patterns(root).unwrap();
    let said: Vec<_> = found
        .iter()
        .map(|p| (&*p.pattern, p.files, p.size))
        .collect();
    assert_eq!(said, [("*.psd", 2, 5005), ("art/*.mov", 1, 5000)]);

    let change = untrack(root, &found[0]).unwrap();
    assert!(!is_given(root, "a.psd") && is_given(root, "art/c.mov"));
    assert!(undo(root, &change).unwrap());
    assert_eq!(patterns(root).unwrap(), found);
}

#[test]
fn a_file_that_git_has_whole_shows_up_as_changed() {
    let dir = repository();
    let root = dir.path();
    write(root, "a.psd", "the whole file");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "a.psd"]);
    let env = TerminalEnv {
        path: std::env::var_os("PATH"),
        ..Default::default()
    };
    let env = find_programs(env, None, &[], None).env;
    // The machines that check each change have one.
    if env.lfs == Lfs::Missing {
        return;
    }
    let changed = || {
        let repo = GixRepository::open(root).unwrap();
        let changes = repo.with_terminal_env(env.clone()).working_changes();
        let changes = changes.unwrap();
        let files = changes.unstaged.into_iter().map(|change| change.path);
        files.collect::<Vec<_>>()
    };
    let change = track(root, "*.psd").unwrap();
    assert_eq!(changed(), [".gitattributes", "a.psd"]);
    assert!(undo(root, &change).unwrap());
    assert!(changed().is_empty());
}
