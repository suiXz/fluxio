mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_core::{CommitId, RepositoryReader, Submodule, SubmoduleState};
use fluxio_git::actions::{Git, GitAction, GitProblem, SubmoduleWork};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::{GixRepository, is_submodule_folder};

/// Git may clone a repository from a folder: the tests have no other.
const ALLOW_FILE: [&str; 2] = ["-c", "protocol.file.allow=always"];

struct Fixture {
    _dir: tempfile::TempDir,
    lib: PathBuf,
    main: PathBuf,
    user: Git,
}

/// `lib` with two commits, and `main` holding it in `vendor/lib` on its first commit.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let (lib, main) = (base.join("lib"), base.join("main"));
    for repo in [&lib, &main] {
        std::fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
    }
    std::fs::write(lib.join("a.txt"), "a").unwrap();
    git(&lib, &["add", "a.txt"]);
    git(&lib, &["commit", "-q", "-m", "first in lib"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "root"]);
    let url = lib.to_str().unwrap().to_owned();
    git_allowed(&main, &["submodule", "add", "-q", &url, "vendor/lib"]);
    git(&main, &["commit", "-q", "-m", "add lib"]);
    std::fs::write(lib.join("b.txt"), "b").unwrap();
    git(&lib, &["add", "b.txt"]);
    git(&lib, &["commit", "-q", "-m", "second in lib"]);
    let script = "exec git -c protocol.file.allow=always \"$@\"";
    let program = fluxio_testkit::program(&base.join("git-allowing-files"), script);
    let user = Git {
        program,
        env: TerminalEnv::default(),
        root: main.clone(),
    };
    Fixture {
        _dir: dir,
        lib,
        main,
        user,
    }
}

fn git_allowed(dir: &Path, args: &[&str]) -> String {
    let all: Vec<&str> = ALLOW_FILE.iter().chain(args).copied().collect();
    git(dir, &all)
}

impl Fixture {
    fn submodules(&self) -> Vec<Submodule> {
        GixRepository::open(&self.main)
            .unwrap()
            .submodules()
            .unwrap()
    }

    fn only(&self) -> Submodule {
        let list = self.submodules();
        assert_eq!(list.len(), 1, "{list:?}");
        list.into_iter().next().unwrap()
    }

    fn sub(&self) -> PathBuf {
        self.main.join("vendor/lib")
    }

    fn lib_head(&self) -> CommitId {
        CommitId::new(git(&self.lib, &["rev-parse", "HEAD"]))
    }

    /// A clone of `main` whose submodule is not cloned.
    fn clone_of_main(&self) -> Git {
        let clone = self.main.parent().unwrap().join("clone");
        let (from, to) = (self.main.to_str().unwrap(), clone.to_str().unwrap());
        git(self.main.parent().unwrap(), &["clone", "-q", from, to]);
        Git {
            root: clone,
            ..self.user.clone()
        }
    }
}

fn problem(result: Result<(), fluxio_git::actions::GitFailure>) -> GitProblem {
    result.unwrap_err().problem.expect("refused by Fluxio")
}

#[test]
fn a_repository_without_submodules_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let demo = common::make_demo(dir.path());
    let list = GixRepository::open(&demo).unwrap().submodules().unwrap();
    assert!(list.is_empty());
}

#[test]
fn a_cloned_submodule_on_its_commit_is_up_to_date() {
    let f = fixture();
    let sub = f.only();
    assert_eq!(sub.name, "vendor/lib");
    assert_eq!(sub.path, "vendor/lib");
    assert_eq!(sub.folder_name(), "lib");
    assert_eq!(sub.url, f.lib.to_str().unwrap());
    assert!(sub.initialized);
    assert!(sub.expected.is_some());
    assert_eq!(sub.current, sub.expected);
    assert_eq!(sub.relation, Some((0, 0)));
    assert_eq!(sub.state(), SubmoduleState::UpToDate);
    assert!(is_submodule_folder(&f.sub()));
    assert!(!is_submodule_folder(&f.main));
}

#[test]
fn another_commit_counts_how_far_ahead_and_behind() {
    let f = fixture();
    git(&f.sub(), &["fetch", "-q", "origin"]);
    git(&f.sub(), &["checkout", "-q", "origin/main"]);
    let sub = f.only();
    assert_eq!(sub.current, Some(f.lib_head()));
    assert_eq!(sub.relation, Some((1, 0)));
    assert_eq!(sub.state(), SubmoduleState::OtherCommit);
    git(&f.main, &["add", "vendor/lib"]);
    git(&f.main, &["commit", "-q", "-m", "lib forward"]);
    git(&f.sub(), &["checkout", "-q", "HEAD~1"]);
    assert_eq!(f.only().relation, Some((0, 1)));
}

#[test]
fn changed_or_new_files_inside_make_it_modified() {
    let f = fixture();
    std::fs::write(f.sub().join("new.txt"), "new").unwrap();
    let sub = f.only();
    assert!(sub.modified);
    assert_eq!(sub.state(), SubmoduleState::Modified);
}

#[test]
fn a_program_configured_by_a_submodule_is_never_run() {
    let f = fixture();
    let (sub, trace) = (f.sub(), f.main.join("trace"));
    let command = format!("touch '{}'; cat", fluxio_testkit::slashed(&trace));
    git(&sub, &["config", "filter.evil.clean", &command]);
    let info = f.main.join(".git/modules/vendor/lib/info");
    std::fs::create_dir_all(&info).unwrap();
    std::fs::write(info.join("attributes"), "*.txt filter=evil\n").unwrap();
    std::fs::write(sub.join("a.txt"), "b").unwrap();
    assert!(f.only().modified);
    assert!(!trace.exists(), "the filter was run");
}

#[test]
fn a_submodule_not_cloned_is_not_initialized() {
    let f = fixture();
    let clone = f.clone_of_main();
    let list = GixRepository::open(&clone.root)
        .unwrap()
        .submodules()
        .unwrap();
    let sub = &list[0];
    assert!(!sub.initialized);
    assert!(!sub.missing);
    assert_eq!(sub.current, None);
    assert_eq!(sub.relation, None);
    assert_eq!(sub.state(), SubmoduleState::NotInitialized);
}

#[test]
fn a_deleted_folder_is_missing() {
    let f = fixture();
    std::fs::remove_dir_all(f.sub()).unwrap();
    assert_eq!(f.only().state(), SubmoduleState::Missing);
}

#[test]
fn branch_of_gitmodules_is_read() {
    let f = fixture();
    git(
        &f.main,
        &[
            "config",
            "-f",
            ".gitmodules",
            "submodule.vendor/lib.branch",
            "main",
        ],
    );
    assert_eq!(f.only().branch.as_deref(), Some("main"));
}

#[test]
fn a_merge_bringing_two_commits_leaves_a_conflict() {
    let f = fixture();
    let first = git(&f.sub(), &["rev-parse", "HEAD"]);
    git(&f.sub(), &["fetch", "-q", "origin"]);
    git(&f.main, &["switch", "-q", "-c", "other"]);
    git(&f.sub(), &["checkout", "-q", "origin/main"]);
    git(&f.main, &["commit", "-q", "-am", "lib forward"]);
    git(&f.main, &["switch", "-q", "main"]);
    git(&f.sub(), &["checkout", "-q", &first]);
    git(
        &f.sub(),
        &["commit", "-q", "--allow-empty", "-m", "elsewhere"],
    );
    git(&f.main, &["commit", "-q", "-am", "lib elsewhere"]);
    let _ = std::process::Command::new("git")
        .current_dir(&f.main)
        .args(["merge", "-q", "other"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output();
    let sub = f.only();
    assert!(sub.conflict);
    assert_eq!(sub.state(), SubmoduleState::Conflict);
    // Its commits are not in this repository: only a whole side can be kept.
    let conflict = GixRepository::open(&f.main).unwrap().conflict("vendor/lib");
    assert_eq!(conflict.unwrap().shape, fluxio_core::ConflictShape::Binary);
    let commit = CommitId::new(first);
    let resolve = GitAction::ResolveSubmodule {
        path: "vendor/lib".into(),
        commit: commit.clone(),
    };
    f.user.run(&resolve).unwrap();
    let sub = f.only();
    assert!(!sub.conflict);
    assert_eq!(sub.expected, Some(commit));
}

#[test]
fn update_clones_and_checks_out_one_or_all() {
    let f = fixture();
    let clone = f.clone_of_main();
    let one = GitAction::UpdateSubmodules {
        paths: vec!["vendor/lib".into()],
    };
    assert!(one.uses_network());
    clone.run(&one).unwrap();
    let read = || {
        let repo = GixRepository::open(&clone.root).unwrap();
        repo.submodules().unwrap().remove(0)
    };
    assert_eq!(read().state(), SubmoduleState::UpToDate);
    git(&clone.root.join("vendor/lib"), &["fetch", "-q", "origin"]);
    git(
        &clone.root.join("vendor/lib"),
        &["checkout", "-q", "origin/main"],
    );
    assert_eq!(read().state(), SubmoduleState::OtherCommit);
    clone
        .run(&GitAction::UpdateSubmodules { paths: vec![] })
        .unwrap();
    assert_eq!(read().state(), SubmoduleState::UpToDate);
}

#[test]
fn update_refuses_a_path_outside_the_repository() {
    let f = fixture();
    for path in ["../lib", "/tmp", ""] {
        let action = GitAction::UpdateSubmodules {
            paths: vec![path.into()],
        };
        assert_eq!(
            problem(f.user.run(&action)),
            GitProblem::OutsideRepository(path.into())
        );
    }
}

#[test]
fn sync_copies_a_changed_url() {
    let f = fixture();
    git(
        &f.main,
        &[
            "config",
            "-f",
            ".gitmodules",
            "submodule.vendor/lib.url",
            "/elsewhere",
        ],
    );
    f.user.run(&GitAction::SyncSubmodules).unwrap();
    let said = git(&f.main, &["config", "submodule.vendor/lib.url"]);
    assert_eq!(said, "/elsewhere");
}

#[test]
fn add_clones_and_stages_with_a_branch() {
    let f = fixture();
    let action = GitAction::AddSubmodule {
        url: f.lib.to_str().unwrap().into(),
        path: "libs/second".into(),
        branch: Some("main".into()),
    };
    assert!(action.uses_network());
    f.user.run(&action).unwrap();
    let staged = git(&f.main, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, ".gitmodules\nlibs/second");
    let list = f.submodules();
    let second = list.iter().find(|s| s.path == "libs/second").unwrap();
    assert_eq!(second.branch.as_deref(), Some("main"));
    assert_eq!(second.current, Some(f.lib_head()));
}

#[test]
fn add_refuses_what_git_would_fail_on() {
    let f = fixture();
    let add = |url: &str, path: &str, branch: Option<&str>| GitAction::AddSubmodule {
        url: url.into(),
        path: path.into(),
        branch: branch.map(Into::into),
    };
    let url = f.lib.to_str().unwrap();
    assert_eq!(
        problem(f.user.run(&add(" ", "x", None))),
        GitProblem::EmptyUrl
    );
    assert_eq!(
        problem(f.user.run(&add(url, "../x", None))),
        GitProblem::OutsideRepository("../x".into())
    );
    std::fs::create_dir(f.main.join("full")).unwrap();
    std::fs::write(f.main.join("full/file"), "x").unwrap();
    assert_eq!(
        problem(f.user.run(&add(url, "full", None))),
        GitProblem::FolderNotEmpty(f.main.join("full"))
    );
    assert_eq!(
        problem(f.user.run(&add(url, "x", Some("-b")))),
        GitProblem::InvalidName("-b".into())
    );
}

#[test]
fn add_says_what_git_says_when_the_url_does_not_answer() {
    let f = fixture();
    let action = GitAction::AddSubmodule {
        url: f
            .main
            .parent()
            .unwrap()
            .join("nope")
            .to_str()
            .unwrap()
            .into(),
        path: "nope".into(),
        branch: None,
    };
    let failure = f.user.run(&action).unwrap_err();
    assert_eq!(failure.problem, None);
    assert!(failure.message.contains("nope"), "{}", failure.message);
}

#[test]
fn remove_takes_it_out_of_the_index_and_gitmodules() {
    let f = fixture();
    let action = GitAction::RemoveSubmodule {
        path: "vendor/lib".into(),
        force: false,
    };
    f.user.run(&action).unwrap();
    assert!(!f.sub().exists());
    let staged = git(&f.main, &["diff", "--cached", "--name-only"]);
    assert_eq!(staged, ".gitmodules\nvendor/lib");
    assert!(f.submodules().is_empty());
}

#[test]
fn remove_counts_the_work_it_would_lose_unless_forced() {
    let f = fixture();
    std::fs::write(f.sub().join("new.txt"), "new").unwrap();
    git(&f.sub(), &["commit", "-q", "--allow-empty", "-m", "local"]);
    let work = f.user.submodule_work("vendor/lib");
    assert_eq!(
        work,
        SubmoduleWork {
            files: 1,
            unpushed: 1
        }
    );
    let remove = |force| GitAction::RemoveSubmodule {
        path: "vendor/lib".into(),
        force,
    };
    assert_eq!(
        problem(f.user.run(&remove(false))),
        GitProblem::SubmoduleDirty(work)
    );
    assert!(f.sub().join("new.txt").exists());
    f.user.run(&remove(true)).unwrap();
    assert!(!f.sub().exists());
}

#[test]
fn no_work_is_counted_in_a_submodule_not_cloned() {
    let f = fixture();
    let clone = f.clone_of_main();
    assert!(clone.submodule_work("vendor/lib").is_empty());
    assert!(clone.submodule_work("../x").is_empty());
}

#[test]
fn log_lists_the_commits_between_two_commits() {
    let f = fixture();
    let first = CommitId::new(git(&f.sub(), &["rev-parse", "HEAD"]));
    git(&f.sub(), &["fetch", "-q", "origin"]);
    let second = f.lib_head();
    let repo = GixRepository::open(&f.main).unwrap();
    let forward = repo.submodule_log("vendor/lib", &first, &second).unwrap();
    let forward = forward.expect("both commits are there");
    assert_eq!(forward.ahead.len(), 1);
    assert_eq!(forward.ahead[0].summary, "second in lib");
    assert!(forward.behind.is_empty());
    let back = repo.submodule_log("vendor/lib", &second, &first).unwrap();
    assert_eq!(back.unwrap().behind[0].summary, "second in lib");
}

#[test]
fn no_log_without_one_of_the_commits_or_the_clone() {
    let f = fixture();
    let first = CommitId::new(git(&f.sub(), &["rev-parse", "HEAD"]));
    let repo = GixRepository::open(&f.main).unwrap();
    // The second commit has not been fetched in the submodule.
    let log = repo
        .submodule_log("vendor/lib", &first, &f.lib_head())
        .unwrap();
    assert_eq!(log, None);
    let log = repo.submodule_log("elsewhere", &first, &first).unwrap();
    assert_eq!(log, None);
}

#[test]
fn restore_brings_back_a_removal_not_committed_without_the_network() {
    let f = fixture();
    let head = f.only().current;
    let remove = GitAction::RemoveSubmodule {
        path: "vendor/lib".into(),
        force: false,
    };
    f.user.run(&remove).unwrap();
    // The clone stays in .git/modules: the remote is not needed again.
    std::fs::rename(&f.lib, f.lib.with_extension("gone")).unwrap();
    let restore = GitAction::RestoreSubmodule {
        path: "vendor/lib".into(),
    };
    f.user.run(&restore).unwrap();
    assert_eq!(git(&f.main, &["status", "--porcelain"]), "");
    let sub = f.only();
    assert_eq!(sub.state(), SubmoduleState::UpToDate);
    assert_eq!(sub.current, head);
}

#[test]
fn restore_refuses_a_path_outside_the_repository() {
    let f = fixture();
    let restore = GitAction::RestoreSubmodule {
        path: "../lib".into(),
    };
    assert_eq!(
        problem(f.user.run(&restore)),
        GitProblem::OutsideRepository("../lib".into())
    );
}
