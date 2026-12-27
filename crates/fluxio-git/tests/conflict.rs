mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{git, make_demo};
use fluxio_core::{ChunkKind, ConflictShape, ReadError, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{GitAction, GitProblem, GitStage};
use fluxio_git::unresolve::Outcome;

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
    let paths = vec![path.to_owned()];
    let (kept, deleted) = match keep {
        Some(_) => (paths, Vec::new()),
        None => (Vec::new(), paths),
    };
    GitAction::ResolveWhole {
        stage: keep.unwrap_or(GitStage::Ours),
        keep: kept,
        delete: deleted,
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

#[test]
fn a_link_or_a_large_file_pointer_is_chosen_whole() {
    let f = fixture();
    let link = |dir: &Path, target: &str| {
        let _ = std::fs::remove_file(dir.join("link"));
        fluxio_testkit::link_file(target, &dir.join("link"));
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

/// Two texts, a file deleted by the other side and a binary, all in conflict.
fn diverged_together(f: &Fixture) {
    type File<'a> = (&'a str, &'a [u8], Option<&'a [u8]>, &'a [u8]);
    let files: [File; 4] = [
        ("a é.txt", b"a\n", Some(b"b\n"), b"c\n"),
        ("b.txt", b"a\n", Some(b"b\n"), b"c\n"),
        ("gone.txt", b"a\n", None, b"a\nmine\n"),
        ("logo.bin", b"\0a", Some(b"\0b"), b"\0c"),
    ];
    for (file, base, ..) in files {
        std::fs::write(f.other.join(file), base).unwrap();
    }
    git(&f.other, &["add", "."]);
    git(&f.other, &["commit", "-q", "-m", "Base"]);
    git(&f.other, &["push", "-q", "origin", "main"]);
    git(&f.demo, &["pull", "-q", "--ff-only"]);
    for (file, _, theirs, mine) in files {
        match theirs {
            Some(theirs) => std::fs::write(f.other.join(file), theirs).unwrap(),
            None => std::fs::remove_file(f.other.join(file)).unwrap(),
        }
        std::fs::write(f.demo.join(file), mine).unwrap();
    }
    git(&f.other, &["commit", "-q", "-am", "Theirs"]);
    git(&f.other, &["push", "-q", "origin", "main"]);
    git(&f.demo, &["commit", "-q", "-am", "Mine"]);
    git(&f.demo, &["fetch", "-q"]);
    try_git(&f.demo, &["merge", "origin/main"]);
}

const SEVERAL: [&str; 4] = ["a é.txt", "b.txt", "gone.txt", "logo.bin"];

fn stages(f: &Fixture) -> String {
    git(&f.demo, &["ls-files", "--unmerged", "-z"])
}

fn unresolve(paths: &[&str]) -> GitAction {
    GitAction::Unresolve {
        paths: paths.iter().map(|path| path.to_string()).collect(),
    }
}

#[test]
fn every_file_in_conflict_is_read_at_once() {
    let f = fixture();
    diverged_together(&f);
    let all = f.reader().conflicts().unwrap();
    assert_eq!((all.left.name.as_str(), all.left_is_ours), ("main", true));
    assert_eq!(all.right.name, "origin/main");
    let paths: Vec<_> = all.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, SEVERAL);
    for file in &all.files {
        assert_eq!(*file, f.reader().conflict(&file.path).unwrap());
    }
}

#[test]
fn several_files_take_the_same_side() {
    let f = fixture();
    diverged_together(&f);
    let action = GitAction::ResolveWhole {
        stage: GitStage::Theirs,
        keep: ["a é.txt", "b.txt", "logo.bin"].map(String::from).into(),
        delete: vec!["gone.txt".into()],
    };
    f.user().run(&action).unwrap();
    assert!(!f.unmerged());
    let read = |file| std::fs::read(f.demo.join(file)).ok();
    assert_eq!(read("a é.txt").as_deref(), Some(&b"b\n"[..]));
    assert_eq!(read("logo.bin").as_deref(), Some(&b"\0b"[..]));
    assert_eq!(read("gone.txt"), None);
}

#[test]
fn resolved_files_are_remembered_with_what_became_of_them() {
    let f = fixture();
    diverged_together(&f);
    assert_eq!(f.user().resolved_conflicts(), []);
    f.user()
        .run(&whole("a é.txt", Some(GitStage::Theirs)))
        .unwrap();
    f.user().run(&whole("gone.txt", None)).unwrap();
    std::fs::write(f.demo.join("b.txt"), "mixed\n").unwrap();
    git(&f.demo, &["add", "b.txt"]);
    let resolved = f.user().resolved_conflicts();
    let resolved: Vec<_> = resolved
        .iter()
        .map(|file| (file.path.as_str(), file.outcome))
        .collect();
    let expected = [
        ("a é.txt", Outcome::Kept(GitStage::Theirs)),
        ("b.txt", Outcome::Own),
        ("gone.txt", Outcome::Deleted),
    ];
    assert_eq!(resolved, expected);
}

#[test]
fn resolved_files_go_back_in_conflict() {
    for keep in [Some(GitStage::Ours), Some(GitStage::Theirs), None] {
        let f = fixture();
        diverged_together(&f);
        let before = stages(&f);
        for path in SEVERAL {
            // Nothing to keep where the other side deleted the file.
            let keep = keep.filter(|side| path != "gone.txt" || *side == GitStage::Ours);
            f.user().run(&whole(path, keep)).unwrap();
        }
        assert!(!f.unmerged());
        f.user().run(&unresolve(&SEVERAL)).unwrap();
        assert_eq!(stages(&f), before, "{keep:?}");
        let read = |file| std::fs::read(f.demo.join(file)).unwrap();
        let text = String::from_utf8(read("b.txt")).unwrap();
        assert!(text.starts_with("<<<<<<<") && text.contains("c\n=======\nb\n"));
        assert_eq!(read("gone.txt"), b"a\nmine\n");
        assert_eq!(read("logo.bin"), b"\0c");
        assert_eq!(f.user().resolved_conflicts(), []);
    }
}

#[test]
fn a_file_goes_back_in_conflict_during_a_rebase() {
    let f = fixture();
    f.diverge("notes.txt", b"a\n", None, b"a\nmine\n");
    try_git(&f.demo, &["rebase", "origin/main"]);
    let before = stages(&f);
    assert!(!before.is_empty());
    f.user().run(&whole("notes.txt", None)).unwrap();
    f.user().run(&unresolve(&["notes.txt"])).unwrap();
    assert_eq!(stages(&f), before);
    let text = std::fs::read(f.demo.join("notes.txt")).unwrap();
    assert_eq!(text, b"a\nmine\n");
}

#[test]
fn a_file_that_was_not_in_conflict_is_left_alone() {
    let f = fixture();
    let failure = f.user().run(&unresolve(&["README.md"])).unwrap_err();
    let forgotten = GitProblem::ConflictForgotten("README.md".into());
    assert_eq!(failure.problem, Some(forgotten));
    assert!(!f.unmerged());
}
