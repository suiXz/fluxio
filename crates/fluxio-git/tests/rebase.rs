mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_core::{
    CommitId, OperationKind, ReadError, RebaseAction, RebasePlan, RepositoryReader, Stop,
};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    user: Git,
}

/// A base, then one, two, three and four, each in its own file; in a folder a shell would trip on.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("it's a repo");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.test"]);
    write_commit(&root, "base.txt", "base\n", "Base");
    git(&root, &["tag", "base"]);
    for name in ["one", "two", "three", "four"] {
        write_commit(&root, &format!("{name}.txt"), "x\n", name);
    }
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.clone(),
    };
    Fixture {
        _dir: dir,
        root,
        user,
    }
}

fn write_commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-q", "-m", message]);
}

impl Fixture {
    fn id(&self, rev: &str) -> CommitId {
        CommitId::new(git(&self.root, &["rev-parse", rev]))
    }

    fn repo(&self) -> GixRepository {
        GixRepository::open(&self.root).unwrap()
    }

    /// The plan of the four commits after the base.
    fn plan(&self) -> RebasePlan {
        self.repo().rebase_plan(&self.id("base")).unwrap()
    }

    fn run(&self, plan: RebasePlan) -> Result<(), fluxio_git::actions::GitFailure> {
        self.run_with(plan, Vec::new(), false)
    }

    fn run_with(
        &self,
        plan: RebasePlan,
        branches: Vec<(String, CommitId)>,
        autostash: bool,
    ) -> Result<(), fluxio_git::actions::GitFailure> {
        let onto = plan.base.clone();
        self.user.run(&GitAction::RebaseInteractive {
            onto,
            plan,
            branches,
            autostash,
        })
    }

    /// Subjects from the newest, down to the base excluded.
    fn subjects(&self) -> Vec<String> {
        let log = git(&self.root, &["log", "--format=%s", "base..HEAD"]);
        log.lines().map(str::to_owned).collect()
    }

    fn message(&self, rev: &str) -> String {
        git(&self.root, &["log", "-1", "--format=%B", rev])
    }

    fn files_left(&self) -> bool {
        let dir = git(&self.root, &["rev-parse", "--absolute-git-dir"]);
        Path::new(&dir).join("fluxio-rebase").exists()
    }
}

#[test]
fn the_plan_lists_the_commits_after_the_base_newest_first() {
    let fixture = fixture();
    let plan = fixture.plan();
    let summaries: Vec<&str> = plan.steps.iter().map(|s| s.summary.as_str()).collect();
    assert_eq!(summaries, ["four", "three", "two", "one"]);
    assert_eq!(plan.steps[0].message, "four\n");
    assert!(plan.steps.iter().all(|s| s.action == RebaseAction::Pick));
}

#[test]
fn a_merge_in_the_range_is_refused() {
    let fixture = fixture();
    git(&fixture.root, &["switch", "-q", "-c", "side", "main~1"]);
    write_commit(&fixture.root, "side.txt", "side\n", "side");
    git(&fixture.root, &["switch", "-q", "main"]);
    git(
        &fixture.root,
        &["merge", "-q", "--no-ff", "-m", "Merge side", "side"],
    );
    let merge = fixture.id("HEAD");
    let base = fixture.id("base");
    let result = fixture.repo().rebase_plan(&base);
    assert!(matches!(result, Err(ReadError::MergeInRange(id)) if id == merge));
}

#[test]
fn a_commit_outside_the_branch_is_refused() {
    let fixture = fixture();
    git(&fixture.root, &["switch", "-q", "--orphan", "other"]);
    write_commit(&fixture.root, "other.txt", "other\n", "other");
    let other = fixture.id("HEAD");
    git(&fixture.root, &["switch", "-q", "main"]);
    let result = fixture.repo().rebase_plan(&other);
    assert!(matches!(result, Err(ReadError::NotAncestor(id)) if id == other));
}

#[test]
fn reordering_replays_the_commits_in_the_new_order() {
    let fixture = fixture();
    let mut plan = fixture.plan();
    assert!(plan.move_to(3, 0));
    fixture.run(plan).unwrap();
    assert_eq!(fixture.subjects(), ["one", "four", "three", "two"]);
    assert!(!fixture.files_left());
}

#[test]
fn squash_fixup_reword_and_drop_give_the_messages_of_the_plan() {
    let fixture = fixture();
    let mut plan = fixture.plan();
    plan.set_action(0, RebaseAction::Fixup);
    plan.set_action(1, RebaseAction::Squash);
    plan.set_message(1, "two and three\n\nwith four".into());
    plan.set_action(3, RebaseAction::Drop);
    fixture.run(plan).unwrap();
    assert_eq!(fixture.subjects(), ["two and three"]);
    assert_eq!(fixture.message("HEAD"), "two and three\n\nwith four");
    assert!(fixture.root.join("four.txt").exists());
    assert!(!fixture.root.join("one.txt").exists());

    let mut plan = fixture.repo().rebase_plan(&fixture.id("main~1")).unwrap();
    plan.set_action(0, RebaseAction::Reword);
    plan.set_message(0, "It's \"new\"; $HOME `x`".into());
    fixture.run(plan).unwrap();
    assert_eq!(fixture.message("HEAD"), "It's \"new\"; $HOME `x`");
    assert!(!fixture.files_left());
}

#[test]
fn an_edit_stops_and_continue_adds_the_staged_files_to_the_commit() {
    let fixture = fixture();
    let mut plan = fixture.plan();
    plan.set_action(2, RebaseAction::Edit);
    plan.set_action(0, RebaseAction::Reword);
    plan.set_message(0, "four, reworded".into());
    fixture.run(plan).unwrap();
    let operation = fixture.repo().operation().unwrap().unwrap();
    assert_eq!(operation.kind, OperationKind::Rebase);
    assert_eq!(operation.stopped, Some(Stop::Edit(fixture.id("HEAD"))));
    assert!(fixture.files_left());

    std::fs::write(fixture.root.join("extra.txt"), "extra\n").unwrap();
    git(&fixture.root, &["add", "extra.txt"]);
    fixture
        .user
        .run(&GitAction::Continue(OperationKind::Rebase))
        .unwrap();
    assert_eq!(fixture.repo().operation().unwrap(), None);
    assert_eq!(
        fixture.subjects(),
        ["four, reworded", "three", "two", "one"]
    );
    let files = git(
        &fixture.root,
        &["show", "--format=", "--name-only", "HEAD~2"],
    );
    assert_eq!(files, "extra.txt\ntwo.txt");
    assert!(!fixture.files_left());
}

#[test]
fn a_conflict_waits_and_abort_puts_everything_back() {
    let fixture = fixture();
    write_commit(&fixture.root, "one.txt", "changed\n", "five");
    let before = fixture.id("HEAD");
    let mut plan = fixture.repo().rebase_plan(&fixture.id("base")).unwrap();
    // "five" changes the file "one" creates: before it, it has nothing to change.
    assert!(plan.move_to(0, 4));
    let failure = fixture.run(plan).unwrap_err();
    assert!(failure.done, "{}", failure.message);
    assert_eq!(failure.files, ["one.txt"]);
    let operation = fixture.repo().operation().unwrap().unwrap();
    assert_eq!(operation.step, Some((1, 5)));
    assert_eq!(operation.stopped, None);

    fixture
        .user
        .run(&GitAction::Abort(OperationKind::Rebase))
        .unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert!(!fixture.files_left());
}

#[test]
fn branches_on_the_commits_move_along() {
    let fixture = fixture();
    git(&fixture.root, &["branch", "ui", "main~1"]);
    let mut plan = fixture.plan();
    plan.set_action(2, RebaseAction::Drop);
    let three = fixture.id("main~1");
    fixture
        .run_with(plan, vec![("ui".into(), three)], false)
        .unwrap();
    assert_eq!(fixture.id("ui"), fixture.id("main~1"));
    assert_eq!(fixture.subjects(), ["four", "three", "one"]);
}

#[test]
fn changed_files_stop_the_rebase_unless_put_aside() {
    let fixture = fixture();
    std::fs::write(fixture.root.join("base.txt"), "changed\n").unwrap();
    let mut plan = fixture.plan();
    plan.set_action(0, RebaseAction::Drop);
    let failure = fixture.run(plan.clone()).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::LocalChanges));
    assert_eq!(fixture.subjects().len(), 4);

    fixture.run_with(plan, Vec::new(), true).unwrap();
    assert_eq!(fixture.subjects(), ["three", "two", "one"]);
    let text = std::fs::read_to_string(fixture.root.join("base.txt")).unwrap();
    assert_eq!(text, "changed\n");
}

#[test]
fn a_plan_that_cannot_run_is_refused_before_git() {
    let fixture = fixture();
    let mut plan = fixture.plan();
    plan.set_action(3, RebaseAction::Squash);
    let failure = fixture.run(plan).unwrap_err();
    assert_eq!(failure.problem, Some(GitProblem::InvalidPlan));

    let mut plan = fixture.plan();
    plan.base = CommitId::new("--exec=false");
    let failure = fixture.run(plan).unwrap_err();
    assert!(matches!(failure.problem, Some(GitProblem::InvalidName(_))));
}

#[test]
fn a_plain_rebase_moves_the_branch_onto_another() {
    let fixture = fixture();
    git(&fixture.root, &["switch", "-q", "-c", "side", "main~2"]);
    write_commit(&fixture.root, "side.txt", "side\n", "side");
    let onto = fixture.id("main");
    fixture
        .user
        .run(&GitAction::Rebase {
            onto: onto.clone(),
            autostash: false,
        })
        .unwrap();
    assert_eq!(fixture.id("HEAD~1"), onto);
}
