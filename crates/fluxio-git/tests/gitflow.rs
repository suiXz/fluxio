//! GitFlow: reading its settings and preparing a repository.

mod common;

use std::path::Path;

use common::git;
use fluxio_core::{FlowKind, GitFlow, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitFailure, GitProblem};
use fluxio_git::programs::TerminalEnv;

fn open() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "first"],
    );
    dir
}

fn flow(repo: &Path) -> Option<GitFlow> {
    GixRepository::open(repo).unwrap().git_flow()
}

fn prepare(repo: &Path, flow: GitFlow) -> Result<(), GitFailure> {
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: repo.to_path_buf(),
    };
    user.run(&GitAction::PrepareFlow { flow })
}

fn set(repo: &Path, settings: &[(&str, &str)]) {
    for (key, value) in settings {
        git(repo, &["config", key, value]);
    }
}

#[test]
fn a_repository_is_prepared_with_the_settings_of_the_tool() {
    let dir = open();
    let repo = dir.path();
    assert_eq!(flow(repo), None);
    prepare(repo, GitFlow::default()).unwrap();
    assert_eq!(flow(repo), Some(GitFlow::default()));
    let tip = |name: &str| git(repo, &["rev-parse", name]);
    assert_eq!(tip("develop"), tip("main"));
    let settings = git(repo, &["config", "--local", "--get-regexp", "^gitflow"]);
    let expected = "gitflow.branch.master main\n\
        gitflow.branch.develop develop\n\
        gitflow.prefix.feature feature/\n\
        gitflow.prefix.release release/\n\
        gitflow.prefix.hotfix hotfix/\n\
        gitflow.prefix.versiontag v";
    assert_eq!(settings.trim(), expected);
}

#[test]
fn the_branches_of_the_remote_are_taken_before_new_ones() {
    let dir = open();
    let origin = dir.path().join("origin.git");
    let repo = dir.path();
    git(repo, &["init", "-q", "--bare", origin.to_str().unwrap()]);
    git(repo, &["remote", "add", "origin", origin.to_str().unwrap()]);
    git(repo, &["switch", "-q", "-c", "develop"]);
    git(repo, &["commit", "-q", "--allow-empty", "-m", "next"]);
    git(repo, &["push", "-q", "origin", "main", "develop"]);
    let there = git(repo, &["rev-parse", "develop"]);
    git(repo, &["switch", "-q", "main"]);
    git(repo, &["branch", "-q", "-D", "develop"]);
    prepare(repo, GitFlow::default()).unwrap();
    assert_eq!(git(repo, &["rev-parse", "develop"]), there);
    let followed = git(repo, &["rev-parse", "--abbrev-ref", "develop@{upstream}"]);
    assert_eq!(followed.trim(), "origin/develop");
}

#[test]
fn nothing_is_written_when_a_name_is_wrong_or_main_is_missing() {
    let dir = open();
    let problem = |flow| prepare(dir.path(), flow).unwrap_err().problem;
    let no_main = GitFlow {
        main: "trunk".into(),
        ..GitFlow::default()
    };
    assert_eq!(problem(no_main), Some(GitProblem::NoBranch("trunk".into())));
    for wrong in ["-x/", "a b/", "a..b/"] {
        let flow = GitFlow {
            release: wrong.into(),
            ..GitFlow::default()
        };
        assert_eq!(problem(flow), Some(GitProblem::InvalidName(wrong.into())));
    }
    assert_eq!(flow(dir.path()), None);
    assert_eq!(git(dir.path(), &["branch", "--list", "develop"]), "");
}

#[test]
fn a_repository_prepared_by_the_tool_is_known() {
    let dir = open();
    set(
        dir.path(),
        &[
            ("gitflow.branch.master", "main"),
            ("gitflow.branch.develop", "next"),
            ("gitflow.prefix.feature", "feat/"),
            ("gitflow.prefix.versiontag", ""),
        ],
    );
    let flow = flow(dir.path()).unwrap();
    assert_eq!((flow.develop.as_str(), flow.tag.as_str()), ("next", ""));
    assert_eq!(flow.prefix(FlowKind::Feature), "feat/");
    assert_eq!(flow.prefix(FlowKind::Hotfix), "hotfix/");
    assert!(!flow.is_foreign);
}

#[test]
fn a_repository_prepared_by_git_flow_next_is_known() {
    let dir = open();
    set(
        dir.path(),
        &[
            ("gitflow.version", "1.0"),
            ("gitflow.branch.trunk.type", "base"),
            ("gitflow.branch.next.type", "base"),
            ("gitflow.branch.next.parent", "trunk"),
            ("gitflow.branch.feature.type", "topic"),
            ("gitflow.branch.feature.parent", "next"),
            ("gitflow.branch.feature.prefix", "feat/"),
            ("gitflow.branch.release.type", "topic"),
            ("gitflow.branch.release.prefix", "release/"),
            ("gitflow.branch.release.tagprefix", "v"),
            ("gitflow.branch.hotfix.type", "topic"),
            ("gitflow.branch.hotfix.prefix", "fix/"),
        ],
    );
    let expected = GitFlow {
        main: "trunk".into(),
        develop: "next".into(),
        feature: "feat/".into(),
        release: "release/".into(),
        hotfix: "fix/".into(),
        tag: "v".into(),
        is_foreign: true,
    };
    assert_eq!(flow(dir.path()), Some(expected));
}
