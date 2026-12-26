//! Ignoring new files, checked with git itself.

mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_git::ignore;
use fluxio_git::rules::RuleScope;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn repository() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    (dir, root)
}

/// New files git still sees, `.gitignore` left out.
fn seen(root: &Path) -> Vec<String> {
    let files = git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    );
    let files = files.split('\0');
    files
        .filter(|file| !file.is_empty() && *file != ".gitignore")
        .map(str::to_owned)
        .collect()
}

#[test]
fn each_scope_ignores_what_it_says() {
    let cases: [(RuleScope, &str, &[&str]); 3] = [
        (
            RuleScope::File,
            "/build/trace.log",
            &["build/out.txt", "sub/build/trace.log", "trace.log"],
        ),
        (RuleScope::Extension, "*.log", &["build/out.txt"]),
        (
            RuleScope::Folder,
            "/build/",
            &["sub/build/trace.log", "trace.log"],
        ),
    ];
    for (scope, line, left) in cases {
        let (_dir, root) = repository();
        for path in [
            "build/trace.log",
            "build/out.txt",
            "sub/build/trace.log",
            "trace.log",
        ] {
            write(&root, path, "x\n");
        }
        assert_eq!(
            ignore::line(scope, "build/trace.log").as_deref(),
            Some(line)
        );
        ignore::add(&root, line).unwrap();
        assert_eq!(seen(&root), left, "{line}");
    }
}

#[test]
fn a_file_may_have_no_extension_and_no_folder() {
    for path in ["Makefile", ".env", "folder.d/Makefile", "odd."] {
        assert_eq!(ignore::line(RuleScope::Extension, path), None, "{path}");
    }
    assert_eq!(ignore::line(RuleScope::Folder, "notes.txt"), None);
    assert_eq!(RuleScope::Extension.target("a.tar.gz"), Some("gz"));
    assert_eq!(RuleScope::Folder.target("a/b/c.txt"), Some("a/b"));
}

#[test]
fn names_are_never_read_as_patterns() {
    // Names Windows accepts too.
    for name in ["[ab].txt", "#a.txt", "!a.txt", "é à.txt"] {
        let (_dir, root) = repository();
        write(&root, name, "x\n");
        write(&root, "a.txt", "x\n");
        ignore::add(&root, &ignore::line(RuleScope::File, name).unwrap()).unwrap();
        assert_eq!(seen(&root), ["a.txt"], "{name}");
    }
    let line = ignore::line(RuleScope::File, "a*b?c\\d  ");
    assert_eq!(line.as_deref(), Some("/a\\*b\\?c\\\\d\\ \\ "));
}

#[test]
fn the_line_goes_at_the_end_and_can_be_taken_back() {
    let cases = [
        (None, "*.log\n"),
        (Some(""), "*.log\n"),
        (Some("target\n"), "target\n*.log\n"),
        (Some("target"), "target\n*.log\n"),
        (Some("a\r\nb\r\n"), "a\r\nb\r\n*.log\r\n"),
    ];
    for (before, after) in cases {
        let (_dir, root) = repository();
        let file = root.join(".gitignore");
        if let Some(before) = before {
            std::fs::write(&file, before).unwrap();
        }
        let ignored = ignore::add(&root, "*.log").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
        assert!(ignored.undo().unwrap());
        assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), before);
    }
}

#[test]
fn an_undo_leaves_a_file_changed_since() {
    let (_dir, root) = repository();
    let ignored = ignore::add(&root, "*.log").unwrap();
    write(&root, ".gitignore", "*.log\nmine\n");
    assert!(!ignored.undo().unwrap());
    let kept = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert_eq!(kept, "*.log\nmine\n");
    std::fs::remove_file(root.join(".gitignore")).unwrap();
    assert!(!ignored.undo().unwrap());
    assert!(!root.join(".gitignore").exists());
}

#[test]
fn a_name_on_two_lines_is_refused() {
    let (_dir, root) = repository();
    assert!(ignore::add(&root, "/a\nb").is_err());
    assert!(!root.join(".gitignore").exists());
}
