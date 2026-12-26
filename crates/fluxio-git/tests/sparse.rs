//! A repository whose folders are not all on the disk.

mod common;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{OnDisk, RepositoryReader, SparseTree};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::create::{CloneRequest, Creator};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::sparse::ignored_files;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

const FILES: [&str; 6] = [
    "app/main",
    "design/list",
    "design/photos/a[1]",
    "design/videos/b",
    "docs/read me",
    "root",
];

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path()).join("site");
    for file in FILES {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "text\n").unwrap();
    }
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "first"]);
    Fixture { _dir: dir, root }
}

impl Fixture {
    fn choose(&self, folders: Option<&[&str]>) {
        let git = Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: self.root.clone(),
        };
        let owned = |folders: &[&str]| folders.iter().map(|f| f.to_string()).collect();
        let folders = folders.map(owned);
        git.run(&GitAction::ChooseFolders { folders }).unwrap();
    }

    fn open(&self) -> GixRepository {
        GixRepository::open(&self.root).unwrap()
    }

    fn tree(&self) -> SparseTree {
        self.open().sparse_tree().unwrap().unwrap()
    }

    fn there(&self) -> Vec<&str> {
        let files = FILES.into_iter();
        files.filter(|file| self.root.join(file).exists()).collect()
    }
}

fn folders(tree: &SparseTree) -> Vec<&str> {
    match &tree.on_disk {
        OnDisk::Folders(folders) => folders.iter().map(String::as_str).collect(),
        OnDisk::Patterns => panic!("patterns"),
    }
}

#[test]
fn only_the_chosen_folders_stay_on_the_disk() {
    let f = fixture();
    assert_eq!(f.open().sparse_tree().unwrap(), None);
    f.choose(Some(&["design/photos", "docs"]));
    let there = ["design/list", "design/photos/a[1]", "docs/read me", "root"];
    assert_eq!(f.there(), there);
    let tree = f.tree();
    assert_eq!(folders(&tree), ["design/photos", "docs"]);
    assert_eq!(tree.top, ["app", "design", "docs"]);
    assert_eq!(tree.top_on_disk(), 2);
    let mut left_out: Vec<_> = tree.left_out.iter().map(String::as_str).collect();
    left_out.sort_unstable();
    assert_eq!(left_out, ["app/main", "design/videos/b"]);
    for file in FILES {
        assert_eq!(tree.on_disk.has(file), f.root.join(file).exists(), "{file}");
    }
    assert_eq!(f.open().all_paths().unwrap(), FILES);
    f.choose(None);
    assert_eq!(f.there(), FILES);
    assert_eq!(f.open().sparse_tree().unwrap(), None);
}

#[test]
fn what_is_left_out_is_no_change() {
    let f = fixture();
    f.choose(Some(&["docs"]));
    let repo = f.open();
    let changes = repo.working_changes().unwrap();
    assert!(
        changes.unstaged.is_empty() && changes.staged.is_empty(),
        "{changes:?}"
    );
    // The commit still tells about all of its files.
    let id = repo.commits().unwrap().remove(0).id;
    let details = repo.commit_details(&id).unwrap();
    assert_eq!(details.changes.len(), FILES.len());
}

#[test]
fn no_folder_at_all_leaves_the_files_of_the_root() {
    let f = fixture();
    f.choose(Some(&[]));
    assert_eq!(f.there(), ["root"]);
    assert_eq!(folders(&f.tree()), [""; 0]);
    assert_eq!(f.tree().top_on_disk(), 0);
}

#[test]
fn a_name_with_special_characters_is_a_folder_like_the_others() {
    let f = fixture();
    let odd = "-a \"b\" [c]*\\d";
    // Windows has no such names.
    if cfg!(windows) {
        return;
    }
    std::fs::create_dir(f.root.join(odd)).unwrap();
    std::fs::write(f.root.join(odd).join("x"), "").unwrap();
    git(&f.root, &["add", "."]);
    f.choose(Some(&[odd]));
    assert_eq!(folders(&f.tree()), [odd]);
    assert!(f.root.join(odd).join("x").exists());
    assert_eq!(f.there(), ["root"]);
}

#[test]
fn patterns_written_by_hand_are_told_apart() {
    let f = fixture();
    git(
        &f.root,
        &["sparse-checkout", "set", "--no-cone", "*.md", "/app/"],
    );
    assert_eq!(f.tree().on_disk, OnDisk::Patterns);
    assert!(f.tree().left_out.contains("docs/read me"));
    assert!(!f.tree().left_out.contains("app/main"));
}

#[test]
fn a_worktree_has_its_own_folders() {
    let f = fixture();
    f.choose(Some(&["docs"]));
    let other = f.root.with_file_name("other");
    let path = other.to_str().unwrap();
    git(&f.root, &["worktree", "add", "-q", "-b", "side", path]);
    git(&other, &["sparse-checkout", "set", "--cone", "app"]);
    let repo = GixRepository::open(&other).unwrap();
    assert_eq!(folders(&repo.sparse_tree().unwrap().unwrap()), ["app"]);
    assert_eq!(folders(&f.tree()), ["docs"]);
}

#[test]
fn ignored_files_are_found_whole_folders_as_one() {
    let f = fixture();
    std::fs::write(f.root.join(".gitignore"), "*.env\nbuild\n").unwrap();
    std::fs::create_dir(f.root.join("docs/build")).unwrap();
    for file in ["app/secret.env", "docs/build/a", "docs/build/b.env"] {
        std::fs::write(f.root.join(file), "").unwrap();
    }
    let found = ignored_files("git".as_ref(), &TerminalEnv::default(), &f.root);
    assert_eq!(found, ["app/secret.env", "docs/build/"]);
}

#[test]
fn a_clone_can_wait_for_its_folders() {
    let f = fixture();
    let request = CloneRequest {
        address: f.root.display().to_string(),
        folder: f.root.with_file_name("copy"),
        submodules: true,
        scope: Default::default(),
        without_folders: true,
        profile: None,
    };
    let creator = Creator {
        program: "git".into(),
        env: TerminalEnv::default(),
    };
    let never = AtomicBool::new(false);
    creator.clone_repository(&request, &never, |_| {}).unwrap();
    let copy = Fixture {
        _dir: tempfile::tempdir().unwrap(),
        root: request.folder,
    };
    assert_eq!(copy.there(), ["root"]);
    assert_eq!(copy.tree().top_on_disk(), 0);
    copy.choose(Some(&["app"]));
    assert_eq!(copy.there(), ["app/main", "root"]);
}
