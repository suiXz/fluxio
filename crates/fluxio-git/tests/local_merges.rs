mod common;

use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_core::{OperationKind, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem, PullMode};
use fluxio_git::local_merges::{Accepted, AtStake};
use fluxio_git::programs::TerminalEnv;

const EDITS: Accepted = Accepted {
    flat: false,
    edits: true,
};
const ALL: Accepted = Accepted {
    flat: true,
    edits: true,
};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    user: Git,
}

fn write(root: &Path, file: &str, text: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-q", "-m", &format!("Write {file}")]);
}

/// `main` has a commit of its own, `Write mine.txt`, and `origin/main` another one.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["push", "-q", "--set-upstream", "origin", "main"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    for root in [&demo, &parent.join("other")] {
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "user.email", "test@example.test"]);
    }
    let fixture = Fixture {
        user: Git {
            program: "git".into(),
            env: TerminalEnv::default(),
            root: demo.clone(),
        },
        _dir: dir,
        demo,
    };
    fixture.push_elsewhere("theirs.txt");
    write(&fixture.demo, "mine.txt", "mine\n");
    fixture
}

impl Fixture {
    fn push_elsewhere(&self, file: &str) {
        let other = self.demo.parent().unwrap().join("other");
        write(&other, file, "theirs\n");
        git(&other, &["push", "-q", "origin", "main"]);
    }

    /// A branch of one commit for each file, from before the last commit of `main`.
    fn branch(&self, name: &str, files: &[&str]) {
        git(&self.demo, &["switch", "-q", "-c", name, "main~1"]);
        for file in files {
            write(&self.demo, file, name);
        }
        git(&self.demo, &["switch", "-q", "main"]);
    }

    fn merge(&self, name: &str) {
        git(&self.demo, &["merge", "-q", "--no-ff", "--no-edit", name]);
    }

    fn pull(&self, mode: PullMode, accepted: Accepted) -> Result<(), GitFailure> {
        self.user.run(&GitAction::Pull {
            branch: "main".into(),
            remote: "origin".into(),
            upstream: "refs/remotes/origin/main".into(),
            mode,
            stash: false,
            accepted,
        })
    }

    fn at_stake(&self, mode: PullMode, accepted: Accepted) -> AtStake {
        let before = git(&self.demo, &["rev-parse", "HEAD"]);
        let failure = self.pull(mode, accepted).unwrap_err();
        assert_eq!(git(&self.demo, &["rev-parse", "HEAD"]), before);
        match failure.problem {
            Some(GitProblem::MergesAtStake(at_stake)) => *at_stake,
            _ => panic!("{failure:?}"),
        }
    }

    fn local_merges(&self) -> Vec<String> {
        let range = "origin/main..main";
        let said = git(&self.demo, &["log", "--merges", "--format=%s", range]);
        said.lines().map(str::to_owned).collect()
    }

    fn is_on_top(&self) -> bool {
        let base = git(&self.demo, &["merge-base", "main", "origin/main"]);
        base == git(&self.demo, &["rev-parse", "origin/main"])
    }
}

#[test]
fn a_rebase_asks_before_it_takes_a_merge_apart() {
    let fixture = fixture();
    fixture.branch("export", &["a.txt", "b.txt"]);
    fixture.merge("export");
    let at_stake = fixture.at_stake(PullMode::Rebase, Accepted::default());
    assert_eq!(at_stake.edits, []);
    let [merge] = at_stake.merges.as_slice() else {
        panic!("{at_stake:?}");
    };
    assert_eq!(merge.title, "Merge branch 'export'");
    assert_eq!((merge.brought, merge.beside), (2, 1));
    fixture.pull(PullMode::Rebase, ALL).unwrap();
    assert!(fixture.is_on_top());
    assert!(fixture.local_merges().is_empty());
}

#[test]
fn a_rebase_can_keep_the_merges() {
    let fixture = fixture();
    for (name, file) in [("export", "a.txt"), ("login", "b.txt")] {
        fixture.branch(name, &[file]);
        fixture.merge(name);
    }
    fixture
        .pull(PullMode::RebaseMerges, Accepted::default())
        .unwrap();
    assert!(fixture.is_on_top());
    let merges = ["Merge branch 'login'", "Merge branch 'export'"];
    assert_eq!(fixture.local_merges(), merges);
}

#[test]
fn a_rebase_in_a_line_ignores_the_settings_of_git() {
    let fixture = fixture();
    git(&fixture.demo, &["config", "rebase.rebaseMerges", "true"]);
    fixture.branch("export", &["a.txt"]);
    fixture.merge("export");
    fixture.pull(PullMode::Rebase, ALL).unwrap();
    assert!(fixture.local_merges().is_empty());
}

#[test]
fn the_merges_of_the_followed_branch_go_without_a_question() {
    let fixture = fixture();
    git(&fixture.demo, &["fetch", "-q"]);
    fixture.merge("origin/main");
    fixture.push_elsewhere("more.txt");
    fixture.pull(PullMode::Rebase, Accepted::default()).unwrap();
    assert!(fixture.is_on_top());
    assert!(fixture.local_merges().is_empty());
}

#[test]
fn changes_made_by_hand_in_a_merge_are_told() {
    let fixture = fixture();
    fixture.branch("export", &["a.txt"]);
    fixture.merge("export");
    std::fs::write(fixture.demo.join("mine.txt"), "by hand\n").unwrap();
    git(
        &fixture.demo,
        &["commit", "-q", "-a", "--amend", "--no-edit"],
    );
    for mode in [PullMode::Rebase, PullMode::RebaseMerges] {
        let at_stake = fixture.at_stake(mode, Accepted::default());
        let [edits] = at_stake.edits.as_slice() else {
            panic!("{at_stake:?}");
        };
        assert_eq!(edits.title, "Merge branch 'export'");
        assert_eq!(edits.files, ["mine.txt"]);
        assert!(edits.diff.contains(&"-mine".to_owned()), "{edits:?}");
        assert!(edits.diff.contains(&"+by hand".to_owned()), "{edits:?}");
        assert_eq!(at_stake.merges.len(), usize::from(mode == PullMode::Rebase));
    }
    // The merge still has to be asked about.
    let at_stake = fixture.at_stake(PullMode::Rebase, EDITS);
    assert_eq!((at_stake.edits.len(), at_stake.merges.len()), (0, 1));
    fixture.pull(PullMode::RebaseMerges, EDITS).unwrap();
    assert_eq!(fixture.local_merges().len(), 1);
}

/// Both sides wrote the same file, and the merge was resolved.
fn resolved() -> Fixture {
    let fixture = fixture();
    fixture.branch("export", &["mine.txt", "a.txt"]);
    let merge = ["-c", "merge.conflictStyle=merge", "merge", "-q", "export"];
    let root = &fixture.demo;
    let said = std::process::Command::new("git")
        .args(merge)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(!said.status.success());
    std::fs::write(root.join("mine.txt"), "both\n").unwrap();
    git(root, &["commit", "-q", "-a", "--no-edit"]);
    fixture
}

#[test]
fn a_conflict_resolved_in_a_merge_is_not_a_change_by_hand() {
    let at_stake = resolved().at_stake(PullMode::Rebase, Accepted::default());
    assert_eq!((at_stake.edits.len(), at_stake.merges.len()), (0, 1));
}

#[test]
fn a_rebase_stopped_on_a_merge_says_which_one() {
    let fixture = resolved();
    let merge = git(&fixture.demo, &["rev-parse", "main"]);
    let failure = fixture
        .pull(PullMode::RebaseMerges, Accepted::default())
        .unwrap_err();
    assert!(failure.done, "{failure:?}");
    assert_eq!(failure.files, ["mine.txt"]);
    let reader = GixRepository::open(&fixture.demo).unwrap();
    let operation = reader.operation().unwrap().unwrap();
    assert_eq!(operation.kind, OperationKind::Rebase);
    assert_eq!(operation.commit.unwrap().as_str(), merge);
    // Three commits and the merge: what git notes besides does not count.
    assert_eq!(operation.step, Some((4, 4)));

    std::fs::write(fixture.demo.join("mine.txt"), "again\n").unwrap();
    let paths = vec!["mine.txt".into()];
    fixture.user.run(&GitAction::Stage { paths }).unwrap();
    let go_on = GitAction::Continue(OperationKind::Rebase);
    fixture.user.run(&go_on).unwrap();
    assert!(fixture.is_on_top());
    assert_eq!(fixture.local_merges(), ["Merge branch 'export'"]);
}

#[test]
fn a_fast_forward_pull_says_whether_there_are_merges_to_keep() {
    let fixture = fixture();
    let diverged = |has_merges| Some(GitProblem::Diverged { has_merges });
    let refused = || {
        fixture
            .pull(PullMode::FastForward, Accepted::default())
            .unwrap_err()
    };
    assert_eq!(refused().problem, diverged(false));
    fixture.branch("export", &["a.txt"]);
    fixture.merge("export");
    assert_eq!(refused().problem, diverged(true));
}
