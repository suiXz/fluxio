mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{git, make_demo};
use fluxio_core::{ChunkKind, ConflictShape, ReadError, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{GitAction, GitStage};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    other: PathBuf,
}

/// The demo, following `origin/main`, with a clone that pushes to it.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["push", "-q", "--set-upstream", "origin", "main"]);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    Fixture {
        _dir: dir,
        demo,
        other,
    }
}

/// Runs git where it may stop on a conflict.
fn try_git(dir: &Path, args: &[&str]) {
    Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_EDITOR", ":")
        .output()
        .unwrap();
}

impl Fixture {
    /// Both sides change `file` from `base`; the server gets "Theirs", here "Mine".
    fn diverge(&self, file: &str, base: &[u8], theirs: Option<&[u8]>, mine: &[u8]) {
        std::fs::write(self.other.join(file), base).unwrap();
        git(&self.other, &["add", file]);
        git(&self.other, &["commit", "-q", "-m", "Base"]);
        git(&self.other, &["push", "-q", "origin", "main"]);
        git(&self.demo, &["pull", "-q", "--ff-only"]);
        match theirs {
            Some(theirs) => std::fs::write(self.other.join(file), theirs).unwrap(),
            None => std::fs::remove_file(self.other.join(file)).unwrap(),
        }
        git(&self.other, &["commit", "-q", "-am", "Theirs"]);
        git(&self.other, &["push", "-q", "origin", "main"]);
        std::fs::write(self.demo.join(file), mine).unwrap();
        git(&self.demo, &["commit", "-q", "-am", "Mine"]);
        git(&self.demo, &["fetch", "-q"]);
    }

    fn reader(&self) -> GixRepository {
        GixRepository::open(&self.demo).unwrap()
    }
}

#[test]
fn a_merge_conflict_reads_both_sides() {
    let f = fixture();
    f.diverge(
        "README.md",
        b"a\nb\nc\n",
        Some(b"a\nB2\nc\n"),
        b"a\nB1\nc\n",
    );
    try_git(&f.demo, &["merge", "origin/main"]);
    let file = f.reader().conflict("README.md").unwrap();
    assert_eq!(
        (file.left.name.as_str(), file.left.summary.as_str()),
        ("main", "Mine")
    );
    assert_eq!(
        (file.right.name.as_str(), file.right.summary.as_str()),
        ("origin/main", "Theirs")
    );
    assert!(file.left_is_ours);
    let ConflictShape::Text(three) = file.shape else {
        panic!("{:?}", file.shape);
    };
    let conflicts: Vec<_> = three
        .chunks
        .iter()
        .filter(|c| c.kind == ChunkKind::Conflict)
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(three.ours[conflicts[0].ours.clone()], ["B1\n"]);
    assert_eq!(three.theirs[conflicts[0].theirs.clone()], ["B2\n"]);
}

#[test]
fn a_rebase_conflict_puts_your_commit_left() {
    let f = fixture();
    f.diverge(
        "README.md",
        b"a\nb\nc\n",
        Some(b"a\nB2\nc\n"),
        b"a\nB1\nc\n",
    );
    try_git(&f.demo, &["rebase", "origin/main"]);
    let file = f.reader().conflict("README.md").unwrap();
    assert_eq!(
        (file.left.name.as_str(), file.left.summary.as_str()),
        ("main", "Mine")
    );
    assert_eq!(
        (file.right.name.as_str(), file.right.summary.as_str()),
        ("origin/main", "Theirs")
    );
    assert!(!file.left_is_ours);
    let ConflictShape::Text(three) = file.shape else {
        panic!("{:?}", file.shape);
    };
    // Left is your own change, whatever git calls it.
    let conflict = three
        .chunks
        .iter()
        .find(|c| c.kind == ChunkKind::Conflict)
        .unwrap();
    assert_eq!(three.ours[conflict.ours.clone()], ["B1\n"]);
}

#[test]
fn a_file_deleted_on_one_side_has_no_blocks() {
    let f = fixture();
    f.diverge("notes.txt", b"a\n", None, b"a\nmine\n");
    try_git(&f.demo, &["merge", "origin/main"]);
    let file = f.reader().conflict("notes.txt").unwrap();
    assert_eq!(file.shape, ConflictShape::Deleted { by_left: false });
}

#[test]
fn a_binary_or_non_utf8_file_is_binary() {
    for (name, base, theirs, mine) in [
        ("logo.bin", &b"\0a"[..], &b"\0b"[..], &b"\0c"[..]),
        (
            "latin.txt",
            &b"\xe9t\xe9\n"[..],
            &b"hiver\n"[..],
            &b"\xe9t\xe9 2\n"[..],
        ),
    ] {
        let f = fixture();
        f.diverge(name, base, Some(theirs), mine);
        try_git(&f.demo, &["merge", "origin/main"]);
        let file = f.reader().conflict(name).unwrap();
        assert_eq!(file.shape, ConflictShape::Binary, "{name}");
    }
}

#[test]
fn a_resolved_file_is_not_in_conflict() {
    let f = fixture();
    f.diverge(
        "README.md",
        b"a\nb\nc\n",
        Some(b"a\nB2\nc\n"),
        b"a\nB1\nc\n",
    );
    try_git(&f.demo, &["merge", "origin/main"]);
    git(&f.demo, &["add", "README.md"]);
    let err = f.reader().conflict("README.md").unwrap_err();
    assert!(matches!(err, ReadError::NotInConflict(path) if path == "README.md"));
}

impl Fixture {
    fn user(&self) -> fluxio_git::actions::Git {
        fluxio_git::actions::Git {
            program: "git".into(),
            env: fluxio_git::programs::TerminalEnv::default(),
            root: self.demo.clone(),
        }
    }

    fn unmerged(&self) -> bool {
        !git(&self.demo, &["diff", "--name-only", "--diff-filter=U"]).is_empty()
    }
}

fn whole(path: &str, keep: Option<GitStage>) -> GitAction {
    GitAction::ResolveWhole {
        path: path.into(),
        keep,
    }
}

#[test]
fn keeping_one_side_resolves_the_file() {
    let f = fixture();
    f.diverge("logo.bin", b"\0a", Some(b"\0b"), b"\0c");
    try_git(&f.demo, &["merge", "origin/main"]);
    f.user()
        .run(&whole("logo.bin", Some(GitStage::Theirs)))
        .unwrap();
    assert_eq!(std::fs::read(f.demo.join("logo.bin")).unwrap(), b"\0b");
    assert!(!f.unmerged());
}

#[test]
fn a_file_deleted_on_one_side_can_be_kept_or_deleted() {
    for keep in [Some(GitStage::Ours), None] {
        let f = fixture();
        f.diverge("notes.txt", b"a\n", None, b"a\nmine\n");
        try_git(&f.demo, &["merge", "origin/main"]);
        f.user().run(&whole("notes.txt", keep)).unwrap();
        assert!(!f.unmerged(), "{keep:?}");
        let kept = std::fs::read_to_string(f.demo.join("notes.txt")).ok();
        let expected = keep.map(|_| "a\nmine\n".to_owned());
        assert_eq!(kept, expected);
    }
}

#[cfg(unix)]
#[test]
fn a_link_or_a_large_file_pointer_is_chosen_whole() {
    let f = fixture();
    let link = |dir: &Path, target: &str| {
        let _ = std::fs::remove_file(dir.join("link"));
        std::os::unix::fs::symlink(target, dir.join("link")).unwrap();
    };
    link(&f.other, "base");
    git(&f.other, &["add", "link"]);
    git(&f.other, &["commit", "-q", "-m", "Base"]);
    git(&f.other, &["push", "-q", "origin", "main"]);
    git(&f.demo, &["pull", "-q", "--ff-only"]);
    link(&f.other, "theirs");
    git(&f.other, &["commit", "-q", "-am", "Theirs"]);
    git(&f.other, &["push", "-q", "origin", "main"]);
    link(&f.demo, "mine");
    git(&f.demo, &["commit", "-q", "-am", "Mine"]);
    git(&f.demo, &["fetch", "-q"]);
    try_git(&f.demo, &["merge", "origin/main"]);
    let file = f.reader().conflict("link").unwrap();
    assert_eq!(file.shape, ConflictShape::Binary);

    let pointer = |oid: char| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n",
            oid.to_string().repeat(64)
        )
    };
    let g = fixture();
    let (base, theirs, mine) = (pointer('a'), pointer('b'), pointer('c'));
    g.diverge(
        "photo.jpg",
        base.as_bytes(),
        Some(theirs.as_bytes()),
        mine.as_bytes(),
    );
    try_git(&g.demo, &["merge", "origin/main"]);
    let file = g.reader().conflict("photo.jpg").unwrap();
    assert_eq!(file.shape, ConflictShape::Binary);
}
