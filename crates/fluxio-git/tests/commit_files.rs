//! All the files of a commit, and a copy of one of them.

mod common;

use std::path::Path;

use common::git;
use fluxio_core::{CommitId, EntryKind, FileContent, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::programs::TerminalEnv;

fn write(root: &Path, path: &str, content: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

/// Two commits; the second one only changes `README.md`.
fn open() -> (tempfile::TempDir, CommitId) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    write(root, "README.md", b"one\n");
    write(root, "docs/guide/start.md", b"start\r\nend");
    write(root, "src/main.rs", b"fn main() {}\n");
    write(root, "src/ui/row.rs", b"row\n");
    write(root, "logo.png", b"\0\x01png");
    let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12345\n";
    write(root, "film.mov", pointer);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "first"]);
    let first = git(root, &["rev-parse", "HEAD"]);
    let link = format!("160000,{},libs", first.trim());
    git(root, &["update-index", "--add", "--cacheinfo", &link]);
    std::fs::create_dir(root.join("libs")).unwrap();
    write(root, "README.md", b"two\n");
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-q", "-m", "second"]);
    let head = CommitId::new(git(root, &["rev-parse", "HEAD"]).trim());
    (dir, head)
}

#[test]
fn a_folder_is_read_alone_with_its_folders_first() {
    let (dir, head) = open();
    let reader = GixRepository::open(dir.path()).unwrap();
    let names = |folder: &str| -> Vec<(String, String, EntryKind)> {
        let entries = reader.commit_folder(&head, folder).unwrap().into_iter();
        entries.map(|e| (e.name, e.path, e.kind)).collect()
    };
    let entry = |name: &str, path: &str, kind| (name.to_owned(), path.to_owned(), kind);
    assert_eq!(
        names(""),
        [
            entry("docs/guide", "docs/guide", EntryKind::Folder),
            entry("src", "src", EntryKind::Folder),
            entry("README.md", "README.md", EntryKind::File),
            entry("film.mov", "film.mov", EntryKind::File),
            entry("libs", "libs", EntryKind::Submodule),
            entry("logo.png", "logo.png", EntryKind::File),
        ]
    );
    assert_eq!(
        names("src"),
        [
            entry("ui", "src/ui", EntryKind::Folder),
            entry("main.rs", "src/main.rs", EntryKind::File),
        ]
    );
    assert!(reader.commit_folder(&head, "README.md").is_err());
}

#[test]
fn every_file_is_listed_without_the_submodules() {
    let (dir, head) = open();
    let reader = GixRepository::open(dir.path()).unwrap();
    assert_eq!(
        reader.commit_files(&head).unwrap(),
        [
            "README.md",
            "docs/guide/start.md",
            "film.mov",
            "logo.png",
            "src/main.rs",
            "src/ui/row.rs",
        ]
    );
}

#[test]
fn a_file_is_read_as_it_was() {
    let (dir, head) = open();
    let reader = GixRepository::open(dir.path()).unwrap();
    write(dir.path(), "docs/guide/start.md", b"changed\n");
    let content = |path: &str| reader.file_content(&head, path);
    assert_eq!(
        content("docs/guide/start.md").unwrap(),
        FileContent::Text(vec!["start".to_owned(), "end".to_owned()])
    );
    assert_eq!(content("logo.png").unwrap(), FileContent::Binary);
    assert_eq!(content("film.mov").unwrap(), FileContent::Large(12345));
    assert!(content("src").is_err());
    assert!(content("none").is_err());
}

#[test]
fn a_copy_replaces_a_file_only_once_it_is_ready() {
    let (dir, head) = open();
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: dir.path().to_path_buf(),
    };
    let elsewhere = tempfile::tempdir().unwrap();
    let to = elsewhere.path().join("copy.png");
    let save = |path: &str| {
        user.run(&GitAction::SaveCopy {
            commit: head.clone(),
            path: path.to_owned(),
            to: to.clone(),
        })
    };
    save("logo.png").unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"\0\x01png");
    save("src/main.rs").unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"fn main() {}\n");
    assert!(save("none").is_err());
    assert_eq!(std::fs::read(&to).unwrap(), b"fn main() {}\n");
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 1);
    assert_eq!(git(dir.path(), &["status", "--porcelain"]).trim(), "");
}
