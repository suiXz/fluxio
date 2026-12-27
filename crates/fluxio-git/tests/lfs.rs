//! Files kept by Git LFS, with nothing in the settings of the user.

mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{
    ChangeArea, CommitId, DiffSource, FileVersions, LfsSizes, PushTarget, RepositoryReader,
    WholeFile,
};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::ask::{News, Work};
use fluxio_git::create::{CloneRequest, Creator};
use fluxio_git::programs::{GitPrograms, Lfs, TerminalEnv, find_programs};

const MEGABYTE: u64 = 1024 * 1024;

fn pointer(size: u64) -> String {
    let id = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{id}\nsize {size}\n")
}

/// A repository whose last commit changes `a.psd`, as seen without Git LFS.
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let attributes = "*.psd filter=lfs diff=lfs merge=lfs -text\n";
    std::fs::write(dir.path().join(".gitattributes"), attributes).unwrap();
    for size in [12 * MEGABYTE, 14 * MEGABYTE] {
        std::fs::write(dir.path().join("a.psd"), pointer(size)).unwrap();
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "a.psd"]);
    }
    dir
}

fn open(dir: &Path, env: TerminalEnv) -> GixRepository {
    GixRepository::open(dir).unwrap().with_terminal_env(env)
}

fn sizes(old: Option<u64>, new: Option<u64>) -> Option<LfsSizes> {
    Some(LfsSizes { old, new })
}

#[test]
fn a_commit_says_the_sizes_and_not_the_pointers() {
    let dir = repository();
    let repo = open(dir.path(), TerminalEnv::default());
    let head = CommitId::new(git(dir.path(), &["rev-parse", "HEAD"]).trim());
    let expected = sizes(Some(12 * MEGABYTE), Some(14 * MEGABYTE));
    let file = &repo.commit_details(&head).unwrap().changes[0];
    assert_eq!((file.lfs, file.is_binary), (expected, true));
    let diff = repo.file_diff(&head, "a.psd").unwrap();
    assert_eq!((diff.lfs, diff.hunks.len()), (expected, 0));
}

#[test]
fn a_file_too_large_to_be_read_has_its_size() {
    let dir = repository();
    let file = std::fs::File::create(dir.path().join("a.psd")).unwrap();
    file.set_len(40 * MEGABYTE).unwrap();
    std::fs::write(dir.path().join("new.psd"), "new").unwrap();
    let repo = open(dir.path(), TerminalEnv::default());
    let changes = repo.working_changes().unwrap().unstaged;
    let found: Vec<_> = changes.iter().map(|c| (&*c.path, c.lfs)).collect();
    let changed = sizes(Some(14 * MEGABYTE), Some(40 * MEGABYTE));
    assert_eq!(
        found,
        [("a.psd", changed), ("new.psd", sizes(None, Some(3)))]
    );
    let diff = repo.working_file_diff(ChangeArea::Unstaged, "a.psd");
    assert_eq!(diff.unwrap().lfs, changed);
}

#[test]
fn a_deleted_file_has_its_last_size() {
    let dir = repository();
    std::fs::remove_file(dir.path().join("a.psd")).unwrap();
    let repo = open(dir.path(), TerminalEnv::default());
    let changes = repo.working_changes().unwrap().unstaged;
    assert_eq!(changes[0].lfs, sizes(Some(14 * MEGABYTE), None));
}

/// The git of this computer when it has Git LFS, as on the machines that check each change.
fn git_with_lfs() -> Option<GitPrograms> {
    let env = TerminalEnv {
        path: std::env::var_os("PATH"),
        ..Default::default()
    };
    let found = find_programs(env, None, &[], None);
    (found.env.lfs != Lfs::Missing).then_some(found)
}

#[test]
fn git_lfs_works_without_being_set_up() {
    let Some(found) = git_with_lfs() else {
        return;
    };
    let dir = repository();
    let user = Git {
        program: found.programs[0].path.clone(),
        env: found.env.clone(),
        root: dir.path().to_path_buf(),
    };
    std::fs::write(dir.path().join("new.psd"), "the whole file").unwrap();
    let paths = vec!["new.psd".to_owned()];
    user.run(&GitAction::Stage { paths }).unwrap();
    let stored = git(dir.path(), &["cat-file", "blob", ":new.psd"]);
    assert!(stored.ends_with("size 14"), "{stored}");
    // Read again, as after a change of the file that changes nothing.
    std::fs::write(dir.path().join("new.psd"), "the whole file").unwrap();
    let changes = open(dir.path(), found.env).working_changes().unwrap();
    assert!(changes.unstaged.is_empty(), "{changes:?}");
    assert_eq!(changes.staged[0].lfs, sizes(None, Some(14)));
}

#[test]
fn a_clone_goes_on_without_a_file_that_the_server_lacks() {
    let Some(found) = git_with_lfs() else {
        return;
    };
    let from = repository();
    let into = tempfile::tempdir().unwrap();
    let folder = into.path().join("copy");
    let request = CloneRequest {
        address: from.path().to_str().unwrap().to_owned(),
        folder: folder.clone(),
        submodules: false,
        scope: Default::default(),
        without_folders: false,
        profile: None,
    };
    let program = found.programs[0].path.clone();
    let never = AtomicBool::new(false);
    let work = Work::start(
        None,
        &program.clone(),
        found.env.clone(),
        move |env, tell| {
            let program = program.clone();
            Creator { program, env }.clone_repository(&request, &never, tell)
        },
    );
    let mut left_out = None;
    loop {
        match work.next().unwrap() {
            News::LeftOut(problem) => left_out = Some(problem),
            News::Ended(result) => break result.unwrap(),
            _ => {}
        }
    }
    let expected = GitProblem::LargeFilesLeftOut {
        files: vec!["a.psd".to_owned()],
        missing: true,
    };
    assert_eq!(left_out.as_ref(), Some(&expected));
    // Only its pointer is there, which is no change.
    assert_eq!(git(&folder, &["status", "--porcelain"]), "");

    let user = Git {
        program: found.programs[0].path.clone(),
        env: found.env,
        root: folder,
    };
    let failure = user.run(&GitAction::PullLargeFiles).unwrap_err();
    assert_eq!(failure.problem, Some(expected), "{}", failure.message);
}

#[test]
fn a_hook_of_the_user_that_forgets_git_lfs_is_told_and_changed() {
    let Some(found) = git_with_lfs() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (dir.path().join("origin.git"), dir.path().join("work"));
    for folder in [&origin, &root] {
        std::fs::create_dir(folder).unwrap();
    }
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    git(&root, &["init", "-q", "-b", "main"]);
    git(
        &root,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&root, &["config", "core.hooksPath", ".git/hooks"]);
    git(&root, &["config", "user.name", "alice"]);
    git(&root, &["config", "user.email", "alice@example.test"]);
    let hook = root.join(".git/hooks/pre-push");
    fluxio_testkit::write_script(&hook, "#!/bin/sh\ncat >> heard\nexit 0\n");
    std::fs::write(root.join(".gitattributes"), "*.psd filter=lfs -text\n").unwrap();
    std::fs::write(root.join(".gitignore"), "heard\n").unwrap();

    let act = |action: GitAction| {
        let program = found.programs[0].path.clone();
        let root = root.clone();
        let work = Work::<_>::start(None, &program.clone(), found.env.clone(), move |env, _| {
            let (program, root) = (program.clone(), root.clone());
            Git { program, env, root }.run(&action)
        });
        let mut left_out = None;
        loop {
            match work.next().unwrap() {
                News::LeftOut(problem) => left_out = Some(problem),
                News::Ended(result) => break result.map(|()| left_out).unwrap(),
                _ => {}
            }
        }
    };
    let commit = |text: &str| {
        std::fs::write(root.join("a.psd"), text).unwrap();
        let paths = [".gitattributes", ".gitignore", "a.psd"].map(str::to_owned);
        act(GitAction::Stage {
            paths: paths.into(),
        });
        let message = text.to_owned();
        act(GitAction::Commit { message });
    };
    let push = || {
        let target = PushTarget {
            remote: "origin".into(),
            branch: "main".into(),
            follow: false,
        };
        let branch = "main".to_owned();
        act(GitAction::Push { branch, target })
    };
    let is_sent = |id: &str| {
        let folder = origin.join("lfs/objects").join(&id[..2]).join(&id[2..4]);
        folder.join(id).exists()
    };

    commit("one");
    let Some(GitProblem::LargeFilesNotSent {
        remote,
        files,
        can_add: true,
    }) = push()
    else {
        panic!("nothing is said");
    };
    let (id, path) = files[0].clone();
    assert_eq!((&*path, is_sent(&id)), ("a.psd", false));
    let sent = act(GitAction::SendLargeFiles {
        remote,
        ids: vec![id.clone()],
        in_hook: true,
    });
    assert_eq!((sent, is_sent(&id)), (None, true));

    // The rest of the hook still hears what git sends.
    std::fs::remove_file(root.join("heard")).unwrap();
    commit("two");
    assert_eq!(push(), None);
    let pointer = git(&root, &["cat-file", "blob", "HEAD:a.psd"]);
    let id = pointer.split_once("sha256:").unwrap().1.get(..64).unwrap();
    assert!(is_sent(id));
    let heard = std::fs::read_to_string(root.join("heard")).unwrap();
    assert!(heard.starts_with("refs/heads/main "), "{heard}");
}

/// Puts the file of a pointer where Git LFS would, without Git LFS.
fn keep_object(folder: &Path, pointer: &str, data: &[u8]) {
    let id = &pointer.split_once("sha256:").unwrap().1[..64];
    let folder = folder.join("objects").join(&id[..2]).join(&id[2..4]);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(id), data).unwrap();
}

#[test]
fn a_version_kept_by_git_lfs_is_whole_once_it_is_here() {
    let dir = repository();
    let head = DiffSource::Commit(CommitId::new(
        git(dir.path(), &["rev-parse", "HEAD"]).trim(),
    ));
    let read = || {
        let repo = open(dir.path(), TerminalEnv::default());
        repo.file_versions(&head, "a.psd").unwrap()
    };
    let away = |size| {
        let pointer = pointer(size).into_bytes();
        Some(WholeFile::NotDownloaded { size, pointer })
    };
    let expected = FileVersions {
        old: away(12 * MEGABYTE),
        new: away(14 * MEGABYTE),
    };
    assert_eq!(read(), expected);

    keep_object(&dir.path().join(".git/lfs"), &pointer(1), b"the image");
    assert_eq!(read().new, Some(WholeFile::Here(b"the image".to_vec())));

    let moved = dir.path().join("elsewhere");
    git(
        dir.path(),
        &["config", "lfs.storage", moved.to_str().unwrap()],
    );
    assert_eq!(read(), expected);
    keep_object(&moved, &pointer(1), b"moved");
    assert_eq!(read().new, Some(WholeFile::Here(b"moved".to_vec())));
}

#[test]
fn a_version_of_a_file_is_got_from_the_server() {
    let Some(found) = git_with_lfs() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (dir.path().join("origin.git"), dir.path().join("work"));
    std::fs::create_dir(&root).unwrap();
    git(dir.path(), &["init", "-q", "--bare", "origin.git"]);
    git(&root, &["init", "-q", "-b", "main"]);
    git(
        &root,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    std::fs::write(root.join(".gitattributes"), "*.png filter=lfs -text\n").unwrap();
    std::fs::write(root.join("a.png"), "the image").unwrap();
    for (key, value) in [("user.name", "Zoe"), ("user.email", "zoe@example.test")] {
        git(&root, &["config", key, value]);
    }
    let user = Git {
        program: found.programs[0].path.clone(),
        env: found.env,
        root: root.clone(),
    };
    let paths = vec![".gitattributes".to_owned(), "a.png".to_owned()];
    user.run(&GitAction::Stage { paths }).unwrap();
    let message = "a.png".to_owned();
    user.run(&GitAction::Commit { message }).unwrap();
    let target = PushTarget {
        remote: "origin".into(),
        branch: "main".into(),
        follow: false,
    };
    let branch = "main".to_owned();
    user.run(&GitAction::Push { branch, target }).unwrap();
    std::fs::remove_dir_all(root.join(".git/lfs/objects")).unwrap();

    let head = DiffSource::Commit(CommitId::new(git(&root, &["rev-parse", "HEAD"]).trim()));
    let new = || {
        let repo = open(&root, TerminalEnv::default());
        repo.file_versions(&head, "a.png").unwrap().new
    };
    let Some(WholeFile::NotDownloaded { size: 9, pointer }) = new() else {
        panic!("the image is there");
    };
    let download = |pointer: Vec<u8>| {
        user.run(&GitAction::DownloadLargeFile {
            path: "a.png".into(),
            pointers: vec![pointer],
        })
    };
    download(pointer.clone()).unwrap();
    assert_eq!(new(), Some(WholeFile::Here(b"the image".to_vec())));

    let failure = download(self::pointer(5).into_bytes()).unwrap_err();
    let missing = GitProblem::LargeFilesLeftOut {
        files: vec!["a.png".to_owned()],
        missing: true,
    };
    assert_eq!(failure.problem, Some(missing), "{}", failure.message);
}

#[test]
fn both_versions_of_an_uncommitted_file_are_whole() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let write = |data: &[u8]| std::fs::write(dir.path().join("a.png"), data).unwrap();
    write(b"\0one");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "one"]);
    write(b"\0two");
    git(dir.path(), &["add", "-A"]);
    write(b"\0three");
    let repo = open(dir.path(), TerminalEnv::default());
    let here = |data: &[u8]| Some(WholeFile::Here(data.to_vec()));
    let read = |area| repo.file_versions(&DiffSource::Working(area), "a.png");
    let expected = |old, new| FileVersions { old, new };
    assert_eq!(
        read(ChangeArea::Unstaged).unwrap(),
        expected(here(b"\0two"), here(b"\0three"))
    );
    assert_eq!(
        read(ChangeArea::Staged).unwrap(),
        expected(here(b"\0one"), here(b"\0two"))
    );
    let head = CommitId::new(git(dir.path(), &["rev-parse", "HEAD"]).trim());
    assert_eq!(
        repo.file_versions(&DiffSource::Commit(head), "a.png")
            .unwrap(),
        expected(None, here(b"\0one"))
    );
}
