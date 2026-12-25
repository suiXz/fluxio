//! The scripts that a new hook starts from, run by a real shell.
#![cfg(unix)]

use std::path::Path;
use std::process::{Command, Output};

use fluxio_app::model::hook_templates::{Project, Template};

fn git(root: &Path, args: &[&str]) {
    let done = Command::new("git").current_dir(root).args(args).status();
    assert!(done.unwrap().success(), "{args:?}");
}

/// A repository on a branch of this name.
fn repository(branch: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", branch]);
    dir
}

fn run(root: &Path, template: Template, hook: &str, args: &[&str]) -> Output {
    let script = template.script(hook, &Project::read(root));
    let file = root.join("hook");
    std::fs::write(&file, script).unwrap();
    let mut shell = Command::new("sh");
    shell.current_dir(root).arg(file).args(args);
    shell.output().unwrap()
}

#[test]
fn a_protected_branch_takes_no_commit() {
    for (branch, may) in [("main", false), ("feature/main", true)] {
        let repository = repository(branch);
        let ran = run(repository.path(), Template::Protect, "pre-commit", &[]);
        assert_eq!(ran.status.success(), may, "{branch}");
        let said = String::from_utf8(ran.stdout).unwrap();
        assert_eq!(said.contains("No commit on main"), !may);
    }
}

#[test]
fn a_title_needs_a_type() {
    let repository = repository("main");
    let message = repository.path().join("message");
    let titles = [
        ("feat: export", true),
        ("fix(ui)!: close", true),
        ("Merge branch 'a'", true),
        ("Export", false),
        ("feat:export", false),
    ];
    for (title, may) in titles {
        std::fs::write(&message, format!("{title}\n\nbody: x\n")).unwrap();
        let ran = run(
            repository.path(),
            Template::Title,
            "commit-msg",
            &["message"],
        );
        assert_eq!(ran.status.success(), may, "{title}");
    }
}

#[test]
fn the_ticket_of_the_branch_is_added_once() {
    let repository = repository("feature/ABC-12-export");
    let message = repository.path().join("message");
    std::fs::write(&message, "Export\n").unwrap();
    for _ in 0..2 {
        let ran = run(
            repository.path(),
            Template::Ticket,
            "commit-msg",
            &["message"],
        );
        assert!(ran.status.success());
        let text = std::fs::read_to_string(&message).unwrap();
        assert_eq!(text, "Export\n\nRefs: ABC-12\n");
    }
    // An empty message still gives up the commit.
    std::fs::write(&message, "# comment\n").unwrap();
    run(
        repository.path(),
        Template::Ticket,
        "commit-msg",
        &["message"],
    );
    assert_eq!(std::fs::read_to_string(&message).unwrap(), "# comment\n");
}

#[test]
fn packages_are_installed_when_their_list_changes() {
    let repository = repository("main");
    let root = repository.path();
    let script = |hook| Template::Packages.script(hook, &Project::read(root));
    assert!(script("post-merge").contains("git diff --name-only ORIG_HEAD HEAD |"));
    std::fs::write(root.join("yarn.lock"), "").unwrap();
    let script = script("post-checkout");
    assert!(script.contains("list=\"yarn.lock\"") && script.contains("  yarn install\n"));
    assert!(script.contains("git diff --name-only \"$1\" \"$2\" |"));
}

#[test]
fn the_commands_are_the_ones_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let commands = || {
        let project = Project::read(dir.path());
        (project.check, project.test)
    };
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    let given = |check: &str, test: &str| (check.to_owned(), test.to_owned());
    assert_eq!(commands(), given("git diff --cached --check", "make test"));
    write("Makefile", "check:\n\ttrue\n");
    assert_eq!(commands(), given("make check", "make test"));
    write(
        "package.json",
        r#"{"scripts":{"lint":"eslint","test":"jest"}}"#,
    );
    assert_eq!(commands(), given("npm run lint", "npm run test"));
    write("Cargo.toml", "");
    assert_eq!(commands(), given("cargo fmt --check", "cargo test"));
}
