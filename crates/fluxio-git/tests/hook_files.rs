//! The hooks of a repository: found, written, cut and deleted.

mod common;

use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_core::{Hook, HookPlace, HookSet, HookSource, RepositoryReader};
use fluxio_git::hooks::{Room, file_of, joined, room};
use fluxio_git::{GixRepository, hooks};

const CHECK: &str = "#!/bin/sh\ncargo fmt --check\n";
const LFS: &str = "#!/bin/sh\ncommand -v git-lfs >/dev/null || exit 2\ngit lfs pre-push \"$@\"\n";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = fluxio_testkit::real_path(&make_demo(dir.path()));
        git(&root, &["config", "core.hooksPath", ".git/hooks"]);
        Self { _dir: dir, root }
    }

    fn write(&self, path: &str, script: &str) -> PathBuf {
        let file = self.root.join(path);
        hooks::save(&file, script).unwrap();
        file
    }

    fn all(&self) -> HookSet {
        GixRepository::open(&self.root).unwrap().hooks()
    }

    fn only(&self) -> Hook {
        let mut all = self.all().hooks;
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    fn active(&self) -> Vec<String> {
        GixRepository::open(&self.root).unwrap().active_hooks()
    }
}

fn read(file: &Path) -> String {
    std::fs::read_to_string(file).unwrap()
}

#[test]
fn a_hook_is_cut_then_runs_again() {
    let fixture = Fixture::new();
    let file = fixture.write(".git/hooks/pre-commit", CHECK);
    assert_eq!(fixture.all().place, HookPlace::Own);
    let hook = fixture.only();
    assert!(hook.is_on && hook.can_be_changed() && hook.can_be_cut());
    assert_eq!(hook.script.as_deref(), Some(CHECK));
    hooks::turn(&hook, false).unwrap();
    assert!(!file.exists() && fixture.active().is_empty());
    let hook = fixture.only();
    assert!(!hook.is_on && hook.name == "pre-commit");
    hooks::turn(&hook, true).unwrap();
    assert_eq!((read(&file).as_str(), fixture.only().is_on), (CHECK, true));
    assert_eq!(fixture.active(), ["pre-commit"]);
}

#[test]
fn a_cut_hook_never_replaces_another_one() {
    let fixture = Fixture::new();
    let old = fixture.write(".git/hooks/pre-commit.disabled", "old\n");
    fixture.write(".git/hooks/pre-commit", CHECK);
    assert!(hooks::turn(&fixture.only(), false).is_err());
    assert_eq!(read(&old), "old\n");
    assert!(fixture.only().is_on);
}

#[test]
fn a_deleted_hook_comes_back() {
    let fixture = Fixture::new();
    let file = fixture.write(".git/hooks/commit-msg", CHECK);
    let hook = fixture.only();
    hooks::remove(&hook).unwrap();
    assert!(fixture.all().hooks.is_empty());
    hooks::put_back(&hook).unwrap();
    assert_eq!(read(&file), CHECK);
    assert_eq!(fixture.only(), hook);
}

#[test]
fn git_lfs_stays_when_the_hook_that_calls_it_goes() {
    let fixture = Fixture::new();
    let both = format!("{LFS}cargo test\n");
    let file = fixture.write(".git/hooks/pre-push", &both);
    let hook = fixture.only();
    hooks::turn(&hook, false).unwrap();
    assert!(read(&file).contains("git lfs pre-push \"$@\""));
    assert!(!read(&file).contains("cargo test"));
    let all = fixture.all();
    assert_eq!(all.of_lfs, ["pre-push"]);
    assert!(!all.hooks[0].is_on);
    hooks::turn(&all.hooks[0], true).unwrap();
    assert_eq!(read(&file), both);
    assert!(fixture.all().of_lfs.is_empty());
    // One that did not call it does now, for the files to leave still.
    hooks::remove(&fixture.only()).unwrap();
    fixture.write(".git/hooks/pre-push.disabled", CHECK);
    hooks::turn(&fixture.only(), true).unwrap();
    let script = read(&file);
    assert!(script.contains("git lfs pre-push") && script.contains("cargo fmt"));
}

#[test]
fn a_folder_of_the_repository_is_shared() {
    let fixture = Fixture::new();
    git(&fixture.root, &["config", "core.hooksPath", ".githooks"]);
    fixture.write(".githooks/pre-commit", CHECK);
    let shared = HookPlace::Shared(".githooks".into());
    assert_eq!(fixture.all().place, shared);
    let away = fixture.root.join("../hooks");
    git(
        &fixture.root,
        &["config", "core.hooksPath", &away.to_string_lossy()],
    );
    assert_eq!(fixture.all().place, HookPlace::Elsewhere);
}

#[test]
fn the_scripts_of_husky_are_the_ones_of_the_repository() {
    let fixture = Fixture::new();
    git(&fixture.root, &["config", "core.hooksPath", ".husky/_"]);
    fixture.write(".husky/_/pre-commit", ". \"$(dirname \"$0\")/h\"\n");
    fixture.write(".husky/_/pre-push", ". \"$(dirname \"$0\")/h\"\n");
    let file = fixture.write(".husky/pre-commit", "npm test\n");
    let hook = fixture.only();
    assert_eq!(
        (hook.source.clone(), hook.file.clone()),
        (HookSource::Husky, file)
    );
    assert!(hook.can_be_changed() && !hook.can_be_cut());
}

#[test]
fn a_tool_is_named_with_its_file() {
    let fixture = Fixture::new();
    fixture.write(
        ".git/hooks/pre-commit",
        "#!/usr/bin/env bash\n# File generated by pre-commit: https://pre-commit.com\n",
    );
    let file = fixture.root.join(".pre-commit-config.yaml");
    std::fs::write(&file, "repos: []\n").unwrap();
    let hook = fixture.only();
    let expected = HookSource::Tool {
        name: "pre-commit",
        file: Some(file),
    };
    assert_eq!(hook.source, expected);
    assert!(!hook.can_be_changed() && !hook.can_be_cut());
}

#[test]
fn the_hooks_of_the_settings_are_listed() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    git(root, &["config", "hook.lint.command", "make lint"]);
    git(root, &["config", "--add", "hook.lint.event", "pre-commit"]);
    git(root, &["config", "--add", "hook.lint.event", "pre-push"]);
    let all = fixture.all().hooks;
    let names: Vec<_> = all.iter().map(|hook| (&*hook.name, hook.is_on)).collect();
    assert_eq!(names, [("pre-commit", true), ("pre-push", true)]);
    assert_eq!(all[0].script.as_deref(), Some("make lint"));
    let source = HookSource::Settings {
        section: "lint".into(),
        is_local: true,
    };
    assert_eq!(all[0].source, source);
    git(root, &["config", "hook.lint.enabled", "false"]);
    assert!(!fixture.all().hooks[0].is_on);
}

#[test]
fn what_is_not_a_text_is_listed_without_its_script() {
    let fixture = Fixture::new();
    let file = fixture.write(".git/hooks/pre-commit", "");
    std::fs::write(&file, [0x7f, 0x45, 0xff, 0]).unwrap();
    let hook = fixture.only();
    assert!(hook.script.is_none() && !hook.can_be_changed() && hook.can_be_cut());
}

#[test]
fn a_hook_of_the_settings_is_cut_for_this_repository_alone() {
    let fixture = Fixture::new();
    git(&fixture.root, &["config", "hook.format.command", "true"]);
    git(
        &fixture.root,
        &["config", "hook.format.event", "pre-commit"],
    );
    assert!(fixture.only().is_on);
    let env = Default::default();
    hooks::turn_setting(Path::new("git"), &env, &fixture.root, "format", false).unwrap();
    assert!(!fixture.only().is_on);
}

const NEW: &str = "#!/bin/sh\necho new\n";

#[test]
fn new_lines_go_before_what_is_there() {
    let fixture = Fixture::new();
    assert_eq!(room(&fixture.all(), "pre-commit"), Room::Free);
    fixture.write(".git/hooks/pre-commit", "#!/bin/bash\n\nmake check\n");
    let there = room(&fixture.all(), "pre-commit");
    let both = joined(NEW, &there, "pre-commit");
    assert_eq!(both, "#!/bin/bash\necho new\n\nmake check\n");
}

#[test]
fn git_lfs_is_called_after_new_lines_and_comes_back_without_them() {
    let fixture = Fixture::new();
    let lfs = LFS.replace("pre-push", "post-checkout");
    fixture.write(".git/hooks/post-checkout", &lfs);
    let there = room(&fixture.all(), "post-checkout");
    assert_eq!(there, Room::Lfs);
    let both = joined(NEW, &there, "post-checkout");
    assert_eq!(both, format!("{NEW}\ngit lfs post-checkout \"$@\"\n"));
    let file = fixture.write(".git/hooks/post-checkout", &both);
    let hook = fixture.only();
    hooks::turn(&hook, false).unwrap();
    assert!(!read(&file).contains("new") && read(&file).contains("git lfs post-checkout"));
    // Turned on again, a script that did not call it does.
    std::fs::write(file.with_extension("disabled"), NEW).unwrap();
    hooks::turn(&fixture.only(), true).unwrap();
    assert_eq!(read(&file), both);
}

#[test]
fn a_script_that_was_cut_comes_back_after_new_lines() {
    let fixture = Fixture::new();
    let cut = fixture.write(".git/hooks/pre-commit.disabled", CHECK);
    let all = fixture.all();
    let there = room(&all, "pre-commit");
    let both = joined(NEW, &there, "pre-commit");
    hooks::add(&file_of(&all, "pre-commit"), &both, &there).unwrap();
    let hook = fixture.only();
    assert!(hook.is_on && !cut.exists());
    let script = hook.script.unwrap();
    assert_eq!(script, format!("{NEW}\ncargo fmt --check\n"));
}

#[test]
fn nothing_is_added_to_what_is_not_for_a_shell() {
    let fixture = Fixture::new();
    fixture.write(".git/hooks/commit-msg", "#!/usr/bin/env python3\nprint()\n");
    assert_eq!(room(&fixture.all(), "commit-msg"), Room::Taken);
}

#[test]
fn a_hook_for_husky_goes_with_its_scripts() {
    let fixture = Fixture::new();
    git(&fixture.root, &["config", "core.hooksPath", ".husky/_"]);
    std::fs::create_dir_all(fixture.root.join(".husky/_")).unwrap();
    std::fs::write(fixture.root.join(".husky/pre-commit"), "npm test\n").unwrap();
    let all = fixture.all();
    let file = file_of(&all, "pre-push");
    assert!(file.ends_with(".husky/pre-push"), "{file:?}");
    let there = room(&all, "pre-commit");
    assert_eq!(joined(NEW, &there, "pre-commit"), "echo new\n\nnpm test\n");
}
