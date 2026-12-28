mod common;

use std::path::Path;

use common::{git, make_demo};
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem, is_branch_name};
use fluxio_git::programs::TerminalEnv;

fn git_in(root: &Path) -> Git {
    Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_path_buf(),
    }
}

fn demo() -> (tempfile::TempDir, std::path::PathBuf, Git) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let git = git_in(&demo);
    (dir, demo, git)
}

fn switch(branch: &str) -> GitAction {
    GitAction::Switch {
        branch: branch.into(),
    }
}

fn current(root: &Path) -> String {
    git(root, &["branch", "--show-current"])
}

#[test]
fn switching_changes_the_branch_and_its_files() {
    let (_dir, demo, user) = demo();
    assert!(!demo.join("src/report.php").exists());
    user.run(&switch("feature/report")).unwrap();
    assert_eq!(current(&demo), "feature/report");
    assert!(demo.join("src/report.php").exists());
}

#[test]
fn switching_keeps_changes_that_are_not_in_the_way() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("new.txt"), "mine\n").unwrap();
    user.run(&switch("feature/report")).unwrap();
    let kept = std::fs::read_to_string(demo.join("new.txt")).unwrap();
    assert_eq!(kept, "mine\n");
}

#[test]
fn a_refused_switch_changes_nothing_and_names_the_files() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("src/report.php"), "mine\n").unwrap();
    std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    let GitFailure {
        message,
        mut files,
        done,
        ..
    } = user.run(&switch("gh-pages")).unwrap_err();
    files.sort();
    assert_eq!(files, ["README.md"], "{message}");
    assert!(!done);
    let error = user.run(&switch("feature/report")).unwrap_err();
    assert!(
        error.files.contains(&"src/report.php".to_owned()),
        "{error:?}"
    );
    assert_eq!(current(&demo), "main");
    for file in ["src/report.php", "README.md"] {
        assert_eq!(std::fs::read_to_string(demo.join(file)).unwrap(), "mine\n");
    }
}

#[test]
fn a_remote_branch_gives_a_local_one_that_follows_it() {
    let (_dir, demo, user) = demo();
    git(&demo, &["branch", "-D", "feature/export"]);
    user.run(&GitAction::Track {
        branch: "feature/export".into(),
        remote_ref: "refs/remotes/origin/feature/export".into(),
    })
    .unwrap();
    assert_eq!(current(&demo), "feature/export");
    let upstream = git(&demo, &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    assert_eq!(upstream, "origin/feature/export");
}

#[test]
fn a_branch_is_created_on_a_commit_with_or_without_switching() {
    let (_dir, demo, user) = demo();
    let at = CommitId::new(git(&demo, &["rev-parse", "v0.1^{commit}"]));
    for (branch, switch, expected) in [("stay", false, "main"), ("go", true, "go")] {
        user.run(&GitAction::Create {
            branch: branch.into(),
            at: at.clone(),
            switch,
        })
        .unwrap();
        assert_eq!(git(&demo, &["rev-parse", branch]), at.to_string());
        assert_eq!(current(&demo), expected);
    }
}

#[test]
fn a_branch_is_renamed_even_when_checked_out() {
    let (_dir, demo, user) = demo();
    for (from, to) in [("gh-pages", "pages"), ("main", "trunk")] {
        user.run(&GitAction::Rename {
            from: from.into(),
            to: to.into(),
        })
        .unwrap();
        git(
            &demo,
            &["rev-parse", "--verify", &format!("refs/heads/{to}")],
        );
    }
    assert_eq!(current(&demo), "trunk");
}

#[test]
fn renaming_never_replaces_a_branch() {
    let (_dir, demo, user) = demo();
    let before = git(&demo, &["rev-parse", "gh-pages"]);
    let action = GitAction::Rename {
        from: "feature/report".into(),
        to: "gh-pages".into(),
    };
    assert!(user.run(&action).is_err());
    assert_eq!(git(&demo, &["rev-parse", "gh-pages"]), before);
}

#[test]
fn a_branch_is_deleted_only_where_it_was_seen() {
    let (_dir, demo, user) = demo();
    let delete = |branch: &str| {
        user.run(&GitAction::Delete {
            branch: branch.into(),
            at: CommitId::new(git(&demo, &["rev-parse", branch])),
        })
    };
    delete("feature/login").unwrap();
    let error = user.run(&GitAction::Delete {
        branch: "feature/report".into(),
        at: CommitId::new(git(&demo, &["rev-parse", "main"])),
    });
    assert_eq!(error.unwrap_err().problem, Some(GitProblem::HeadMoved));
    let left = git(&demo, &["branch", "--format=%(refname:short)"]);
    assert!(!left.contains("feature/login") && left.contains("feature/report"));
}

#[test]
fn a_name_like_an_option_never_reaches_git() {
    let (_dir, demo, user) = demo();
    let head = git(&demo, &["rev-parse", "HEAD"]);
    git(&demo, &["update-ref", "refs/heads/--detach", &head]);
    let error = user.run(&switch("--detach")).unwrap_err();
    assert!(error.message.contains("--detach"));
    assert_eq!(current(&demo), "main");
}

#[test]
fn a_new_branch_is_refused_on_what_is_not_an_id() {
    let (_dir, demo, user) = demo();
    for (at, switch) in [("--list", false), ("--detach", true), ("main", false)] {
        let refused = user.run(&GitAction::Create {
            branch: "new".into(),
            at: CommitId::new(at),
            switch,
        });
        let problem = GitProblem::InvalidName(at.into());
        assert_eq!(refused.unwrap_err().problem, Some(problem));
    }
    assert_eq!(current(&demo), "main");
    assert_eq!(git(&demo, &["branch", "--list", "new"]), "");
}

#[test]
fn every_id_an_action_holds_is_checked() {
    let (_dir, demo, user) = demo();
    let branch = || "main".to_owned();
    let head = || CommitId::new(git(&demo, &["rev-parse", "HEAD"]));
    let wrong = || CommitId::new("--all");
    let actions = [
        GitAction::Delete {
            branch: branch(),
            at: wrong(),
        },
        GitAction::MoveBranch {
            branch: branch(),
            from: wrong(),
            to: head(),
        },
        GitAction::MoveHead {
            branch: branch(),
            from: Some(wrong()),
            to: None,
        },
        GitAction::UndoTo {
            branch: branch(),
            from: wrong(),
            to: head(),
        },
        GitAction::Amend {
            message: "Again".into(),
            head: wrong(),
        },
        GitAction::TakeVersion {
            commit: wrong(),
            paths: vec!["README.md".into()],
            replace: true,
        },
        GitAction::StashApply { stash: wrong() },
        GitAction::StashPop { stash: wrong() },
        GitAction::StashDrop { stash: wrong() },
    ];
    for action in actions {
        let refused = user.run(&action).unwrap_err().problem;
        let problem = GitProblem::InvalidName("--all".into());
        assert_eq!(refused, Some(problem), "{action:?}");
    }
}

#[test]
fn branch_names_are_checked_like_git_does() {
    let (_dir, demo, _) = demo();
    let names = [
        "feature/new",
        "é-accent",
        "a.b",
        "v1",
        "",
        " ",
        "a b",
        "a..b",
        "a~1",
        "a^",
        "a:b",
        "a?",
        "a*",
        "a[",
        "a\\b",
        "/a",
        "a/",
        "a//b",
        ".a",
        "a/.b",
        "a.lock",
        "a.",
        "@",
        "a@{b",
        "-a",
        "HEAD",
        "a\tb",
    ];
    for name in names {
        let git = std::process::Command::new("git")
            .current_dir(&demo)
            .args(["check-ref-format", "--branch", name])
            .output()
            .unwrap();
        // `@` is the only one git reads as something else there: the current branch.
        let expected = git.status.success() && name != "@";
        assert_eq!(is_branch_name(name), expected, "{name:?}");
    }
}

/// Installs a hook.
fn add_hook(demo: &Path, name: &str, script: &str) {
    let hooks = demo.join(".git").join("hooks");
    fluxio_testkit::write_script(&hooks.join(name), script);
    git(demo, &["config", "core.hooksPath", ".git/hooks"]);
}

#[test]
fn hooks_run_with_the_programs_of_the_terminal() {
    let (dir, demo, mut user) = demo();
    add_hook(&demo, "post-checkout", r#"printf %s "$PATH" > ../seen"#);
    let mut folders = vec![std::path::PathBuf::from("/from/terminal")];
    folders.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    user.env.path = Some(std::env::join_paths(folders).unwrap());
    user.run(&switch("gh-pages")).unwrap();
    let seen = std::fs::read_to_string(dir.path().join("fixture/seen")).unwrap();
    assert!(seen.contains("/from/terminal"), "{seen}");
}

#[test]
fn a_hook_that_fails_after_the_switch_is_told_apart_from_a_refusal() {
    let (_dir, demo, user) = demo();
    add_hook(&demo, "post-checkout", "echo no php here >&2; exit 1");
    let failure = user.run(&switch("gh-pages")).unwrap_err();
    assert!(failure.done);
    assert!(failure.message.contains("no php here"), "{failure:?}");
    assert_eq!(current(&demo), "gh-pages");
}

#[test]
fn a_git_that_is_gone_is_an_error() {
    let (_dir, _demo, mut user) = demo();
    user.program = "/gone/git".into();
    let error = user.run(&switch("gh-pages")).unwrap_err();
    assert!(error.message.contains("/gone/git"));
}

/// Adds a commit to the remote of the demo, as someone else would; returns its id.
fn push_from_elsewhere(dir: &Path) -> String {
    let other = dir.join("other");
    let origin = dir.join("fixture/origin.git");
    git(
        dir,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &["commit", "-q", "--allow-empty", "-m", "From elsewhere"],
    );
    git(&other, &["push", "-q", "origin", "HEAD"]);
    git(&other, &["rev-parse", "HEAD"])
}

#[test]
fn a_fetch_only_moves_the_remote_branches() {
    let (dir, demo, user) = demo();
    let pushed = push_from_elsewhere(dir.path());
    let head = git(&demo, &["rev-parse", "HEAD"]);
    user.run(&GitAction::Fetch { remote: None }).unwrap();
    assert_eq!(git(&demo, &["rev-parse", "origin/main"]), pushed);
    assert_eq!(git(&demo, &["rev-parse", "HEAD"]), head);
}

#[test]
fn a_fetch_that_fails_says_why() {
    let (_dir, demo, user) = demo();
    git(&demo, &["remote", "set-url", "origin", "/gone/origin.git"]);
    let failure = user.run(&GitAction::Fetch { remote: None }).unwrap_err();
    assert!(failure.message.contains("/gone/origin.git"), "{failure:?}");
    assert!(failure.files.is_empty() && !failure.done);
}

#[test]
fn a_fetch_that_hangs_can_be_cancelled() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let (_dir, demo, user) = demo();
    git(
        &demo,
        &["remote", "set-url", "origin", "ssh://nobody.test/repo"],
    );
    git(&demo, &["config", "core.sshCommand", "sleep 30; true"]);
    let cancelled = Arc::new(AtomicBool::new(false));
    let start = std::time::Instant::now();
    let flag = cancelled.clone();
    let run = std::thread::spawn(move || user.run_until(&GitAction::Fetch { remote: None }, &flag));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!run.is_finished());
    cancelled.store(true, Ordering::Relaxed);
    assert_eq!(run.join().unwrap(), Err(GitFailure::default()));
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
}

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn stage(names: &[&str]) -> GitAction {
    GitAction::Stage {
        paths: paths(names),
    }
}

fn unstage(names: &[&str]) -> GitAction {
    GitAction::Unstage {
        paths: paths(names),
    }
}

fn commit(message: &str) -> GitAction {
    GitAction::Commit {
        message: message.into(),
    }
}

/// The demo with an author, as git needs one to commit.
fn demo_with_author() -> (tempfile::TempDir, std::path::PathBuf, Git) {
    let (dir, demo, user) = demo();
    git(&demo, &["config", "user.name", "Dana"]);
    git(&demo, &["config", "user.email", "dana@example.test"]);
    git(&demo, &["config", "commit.gpgSign", "false"]);
    (dir, demo, user)
}

fn status(root: &Path) -> Vec<String> {
    let status = git(root, &["status", "--porcelain", "-uall", "--no-renames"]);
    status.lines().map(str::to_owned).collect()
}

#[test]
fn only_the_given_files_are_staged_then_unstaged() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    std::fs::write(demo.join("new.txt"), "new\n").unwrap();
    std::fs::write(demo.join("other.txt"), "other\n").unwrap();
    std::fs::remove_file(demo.join("src/login.php")).unwrap();
    let before = status(&demo);
    let names = ["README.md", "new.txt", "src/login.php"];
    user.run(&stage(&names)).unwrap();
    assert_eq!(
        status(&demo),
        [
            "M  README.md",
            "A  new.txt",
            "D  src/login.php",
            "?? other.txt"
        ]
    );
    user.run(&unstage(&names)).unwrap();
    assert_eq!(status(&demo), before);
    let kept = std::fs::read_to_string(demo.join("README.md")).unwrap();
    assert_eq!(kept, "changed\n");
    assert!(!demo.join("src/login.php").exists());
}

/// Names that git reads as patterns, unless it is told not to. Windows allows none of the others.
const PATTERNS: &[&str] = match cfg!(windows) {
    true => &["[ab].txt"],
    false => &["[ab].txt", "*.txt", ":(top)x"],
};

#[test]
fn names_are_taken_literally() {
    let (_dir, demo, user) = demo();
    let mut chosen = [PATTERNS, &["--all", "é.txt"]].concat();
    for name in chosen.iter().chain(&["a.txt", "two words.txt"]) {
        std::fs::write(demo.join(name), "x\n").unwrap();
    }
    user.run(&stage(&chosen)).unwrap();
    let quote = "core.quotePath=false";
    let staged = git(&demo, &["-c", quote, "diff", "--cached", "--name-only"]);
    let mut staged: Vec<_> = staged.lines().collect();
    staged.sort_unstable();
    chosen.sort_unstable();
    assert_eq!(staged, chosen);
}

#[test]
fn no_file_given_means_no_file_staged() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("new.txt"), "x\n").unwrap();
    user.run(&stage(&[])).unwrap();
    assert_eq!(status(&demo), ["?? new.txt"]);
    user.run(&stage(&["new.txt"])).unwrap();
    user.run(&unstage(&[])).unwrap();
    assert_eq!(status(&demo), ["A  new.txt"]);
}

#[test]
fn files_are_unstaged_before_the_first_commit() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
    let user = git_in(dir.path());
    user.run(&stage(&["a.txt"])).unwrap();
    user.run(&unstage(&["a.txt"])).unwrap();
    assert_eq!(status(dir.path()), ["?? a.txt"]);
}

#[test]
fn a_commit_takes_the_index_and_the_whole_message() {
    let (_dir, demo, user) = demo_with_author();
    std::fs::write(demo.join("README.md"), "staged\n").unwrap();
    user.run(&stage(&["README.md"])).unwrap();
    std::fs::write(demo.join("README.md"), "later\n").unwrap();
    let message = "--amend\n\n# not a comment\n\nLast line \"quoted\" $HOME";
    user.run(&commit(message)).unwrap();
    assert_eq!(git(&demo, &["log", "-1", "--format=%B"]), message);
    assert_eq!(git(&demo, &["show", "HEAD:README.md"]), "staged");
    assert_eq!(git(&demo, &["rev-list", "--count", "HEAD~1..HEAD"]), "1");
    assert_eq!(status(&demo), [" M README.md"]);
}

#[test]
fn nothing_is_committed_without_a_staged_file() {
    let (_dir, demo, user) = demo_with_author();
    let head = git(&demo, &["rev-parse", "HEAD"]);
    assert!(user.run(&commit("empty")).is_err());
    assert_eq!(git(&demo, &["rev-parse", "HEAD"]), head);
}

#[test]
fn a_hook_that_refuses_says_why_without_its_colors() {
    let (_dir, demo, user) = demo_with_author();
    add_hook(
        &demo,
        "pre-commit",
        r"printf '\033[31mlint failed\033[0m\n'; exit 1",
    );
    let head = git(&demo, &["rev-parse", "HEAD"]);
    std::fs::write(demo.join("README.md"), "x\n").unwrap();
    user.run(&stage(&["README.md"])).unwrap();
    let failure = user.run(&commit("refused")).unwrap_err();
    assert_eq!(failure.message, "lint failed");
    assert_eq!(git(&demo, &["rev-parse", "HEAD"]), head);
    assert_eq!(status(&demo), ["M  README.md"]);
}

#[test]
fn an_amend_replaces_the_last_commit() {
    let (_dir, demo, user) = demo_with_author();
    let parent = git(&demo, &["rev-parse", "HEAD~1"]);
    let head = CommitId::new(git(&demo, &["rev-parse", "HEAD"]));
    let amend = |message: &str, head: &CommitId| GitAction::Amend {
        message: message.into(),
        head: head.clone(),
    };
    user.run(&amend("Better message", &head)).unwrap();
    assert_eq!(git(&demo, &["log", "-1", "--format=%s"]), "Better message");
    assert_eq!(git(&demo, &["rev-parse", "HEAD~1"]), parent);
    // The commit shown is not the last one any more: nothing is replaced.
    let now = git(&demo, &["rev-parse", "HEAD"]);
    assert!(user.run(&amend("Too late", &head)).is_err());
    assert_eq!(git(&demo, &["rev-parse", "HEAD"]), now);
}

fn stashes(root: &Path) -> Vec<CommitId> {
    let list = git(root, &["stash", "list", "--format=%H"]);
    list.lines().map(CommitId::new).collect()
}

fn push(message: &str) -> GitAction {
    GitAction::StashPush {
        message: message.into(),
        paths: Vec::new(),
    }
}

#[test]
fn a_stash_takes_every_file_but_the_ignored_ones_and_gives_them_back() {
    let (_dir, demo, user) = demo_with_author();
    git(&demo, &["stash", "clear"]);
    std::fs::write(demo.join(".git/info/exclude"), "ignored.txt\n").unwrap();
    for name in ["README.md", "new.txt", "ignored.txt"] {
        std::fs::write(demo.join(name), "mine\n").unwrap();
    }
    user.run(&push("--all my work")).unwrap();
    assert!(status(&demo).is_empty());
    assert!(demo.join("ignored.txt").exists());
    let subject = git(&demo, &["stash", "list", "--format=%s"]);
    assert_eq!(subject, "On main: --all my work");

    let stash = stashes(&demo).remove(0);
    user.run(&GitAction::StashApply {
        stash: stash.clone(),
    })
    .unwrap();
    assert_eq!(status(&demo), [" M README.md", "?? new.txt"]);
    assert_eq!(stashes(&demo), std::slice::from_ref(&stash));
    git(&demo, &["checkout", "-q", "README.md"]);
    std::fs::remove_file(demo.join("new.txt")).unwrap();
    user.run(&GitAction::StashPop { stash }).unwrap();
    assert_eq!(status(&demo), [" M README.md", "?? new.txt"]);
    assert!(stashes(&demo).is_empty());
}

#[test]
fn a_stash_is_found_again_after_git_has_renumbered_it() {
    let (_dir, demo, user) = demo_with_author();
    let old = stashes(&demo);
    std::fs::write(demo.join("README.md"), "newer\n").unwrap();
    user.run(&push("")).unwrap();
    // `old[0]` was stash@{0}: it is now stash@{1}.
    let newest = stashes(&demo).remove(0);
    let drop = GitAction::StashDrop {
        stash: old[0].clone(),
    };
    user.run(&drop).unwrap();
    assert_eq!(stashes(&demo), [newest.clone(), old[1].clone()]);
    assert!(user.run(&drop).is_err(), "it is gone");
    assert_eq!(stashes(&demo), [newest, old[1].clone()]);
}

#[test]
fn a_stash_in_conflict_is_kept_and_names_the_files() {
    let (_dir, demo, user) = demo_with_author();
    git(&demo, &["stash", "clear"]);
    std::fs::write(demo.join("README.md"), "stashed\n").unwrap();
    user.run(&push("")).unwrap();
    std::fs::write(demo.join("README.md"), "committed\n").unwrap();
    git(&demo, &["commit", "-q", "-am", "Other"]);
    let stash = stashes(&demo).remove(0);
    let pop = GitAction::StashPop {
        stash: stash.clone(),
    };
    let failure = user.run(&pop).unwrap_err();
    assert!(failure.done, "{failure:?}");
    assert_eq!(failure.files, ["README.md"]);
    assert_eq!(stashes(&demo), [stash]);
    // The conflict is not resolved yet: git refuses to start again, and nothing more is done.
    assert!(!user.run(&pop).unwrap_err().done);
}

#[test]
fn a_stash_never_overwrites_a_modified_file() {
    let (_dir, demo, user) = demo_with_author();
    git(&demo, &["stash", "clear"]);
    std::fs::write(demo.join("README.md"), "stashed\n").unwrap();
    user.run(&push("")).unwrap();
    std::fs::write(demo.join("README.md"), "mine\n").unwrap();
    let stash = stashes(&demo).remove(0);
    let failure = user.run(&GitAction::StashPop { stash }).unwrap_err();
    assert!(!failure.done);
    assert_eq!(failure.files, ["README.md"]);
    let kept = std::fs::read_to_string(demo.join("README.md")).unwrap();
    assert_eq!(kept, "mine\n");
    assert_eq!(stashes(&demo).len(), 1);
}

#[test]
fn a_restore_loses_only_the_unstaged_changes_of_the_given_files() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("README.md"), "staged\n").unwrap();
    git(&demo, &["add", "README.md"]);
    for name in ["README.md", "NOTES.md"] {
        std::fs::write(demo.join(name), "unstaged\n").unwrap();
    }
    std::fs::remove_file(demo.join("src/login.php")).unwrap();
    user.run(&GitAction::Discard {
        changed: paths(&["README.md", "src/login.php"]),
        new: Vec::new(),
        unkept: Vec::new(),
    })
    .unwrap();
    assert_eq!(status(&demo), [" M NOTES.md", "M  README.md"]);
    let kept = std::fs::read_to_string(demo.join("README.md")).unwrap();
    assert_eq!(kept, "staged\n");
    assert!(demo.join("src/login.php").exists());
}

#[test]
fn a_clean_deletes_only_the_given_new_files() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join(".git/info/exclude"), "*.log\n").unwrap();
    std::fs::create_dir(demo.join("new")).unwrap();
    for name in [
        "[ab].txt",
        "a.txt",
        "new/b.txt",
        "new/c.txt",
        "keep.log",
        "--all",
    ] {
        std::fs::write(demo.join(name), "x\n").unwrap();
    }
    user.run(&GitAction::Discard {
        changed: Vec::new(),
        new: paths(&["[ab].txt", "new/b.txt", "keep.log", "README.md", "--all"]),
        unkept: Vec::new(),
    })
    .unwrap();
    for (name, kept) in [
        ("[ab].txt", false),
        ("new/b.txt", false),
        ("--all", false),
        ("a.txt", true),
        ("new/c.txt", true),
        // Ignored, then followed by git.
        ("keep.log", true),
        ("README.md", true),
    ] {
        assert_eq!(demo.join(name).exists(), kept, "{name}");
    }
}

#[test]
fn nothing_is_lost_when_no_file_is_given() {
    let (_dir, demo, user) = demo();
    edit_and_add(&demo);
    let before = status(&demo);
    user.run(&GitAction::Discard {
        changed: Vec::new(),
        new: Vec::new(),
        unkept: Vec::new(),
    })
    .unwrap();
    assert_eq!(status(&demo), before);
}

fn edit_and_add(demo: &Path) {
    std::fs::write(demo.join("README.md"), "changed\n").unwrap();
    std::fs::write(demo.join("new.txt"), "new\n").unwrap();
}

/// The checkout of the commit before the last one of main, on no branch.
fn detach(demo: &Path) -> GitAction {
    let at = CommitId::new(git(demo, &["rev-parse", "main~1"]));
    GitAction::Detach {
        tag: at.short().into(),
        at,
    }
}

#[test]
fn a_commit_refused_for_the_changes_in_its_way_names_them() {
    let (_dir, demo, user) = demo();
    std::fs::write(demo.join("NOTES.md"), "mine\n").unwrap();
    let failure = user.run(&detach(&demo)).unwrap_err();
    assert_eq!(failure.files, ["NOTES.md"]);
    assert!(!failure.done);
    assert_eq!(current(&demo), "main");
}

#[test]
fn a_hook_that_fails_after_the_checkout_of_a_commit_is_told_apart() {
    let (_dir, demo, user) = demo();
    add_hook(&demo, "post-checkout", "echo no php here >&2; exit 1");
    let failure = user.run(&detach(&demo)).unwrap_err();
    assert!(failure.done, "{failure:?}");
    assert_eq!(current(&demo), "");
}
