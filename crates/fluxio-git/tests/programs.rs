use std::path::{Path, PathBuf};

use fluxio_git::programs::{
    GitProgram, TerminalEnv, bundled_git, check_program, find_programs, is_bundled,
};

/// A computer with several gits: `new`, `old`, and `other`, whose git is another program.
struct Computer {
    dir: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let computer = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for (folder, says) in [
            ("new", "git version 2.56.0"),
            ("old", "git version 2.54.0 (Apple Git-157)"),
            ("other", "something else 1.0"),
        ] {
            let folder = computer.path(folder);
            std::fs::create_dir(&folder).unwrap();
            fluxio_testkit::program(&folder.join("git"), &format!("echo '{says}'"));
        }
        computer
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn git(&self, folder: &str) -> PathBuf {
        self.path(folder).join(GIT)
    }

    fn search_path(&self, folders: &[&str]) -> TerminalEnv {
        let folders = folders.iter().map(|name| self.path(name));
        TerminalEnv {
            path: Some(std::env::join_paths(folders).unwrap()),
            ..Default::default()
        }
    }

    fn program(&self, folder: &str, version: &str) -> GitProgram {
        GitProgram {
            path: self.git(folder),
            version: version.into(),
        }
    }
}

const GIT: &str = if cfg!(windows) { "git.exe" } else { "git" };

#[test]
fn a_git_is_recognized_by_its_version() {
    let computer = Computer::new();
    let new = check_program(&computer.git("new"));
    assert_eq!(new, Some(computer.program("new", "2.56.0")));
    let old = check_program(&computer.git("old"));
    let expected = computer.program("old", "2.54.0 (Apple Git-157)");
    assert_eq!(old, Some(expected));
    for not_git in [
        computer.git("other"),
        computer.git("missing"),
        computer.path("new"),
    ] {
        assert_eq!(check_program(&not_git), None, "{not_git:?}");
    }
}

#[test]
fn the_git_of_the_terminal_comes_first() {
    let computer = Computer::new();
    let standard = [computer.git("old"), computer.git("new")];
    let env = computer.search_path(&["missing", "other", "new"]);
    let found = find_programs(env, None, &standard, None);
    assert_eq!(
        found.programs,
        [
            computer.program("new", "2.56.0"),
            computer.program("old", "2.54.0 (Apple Git-157)")
        ]
    );
    assert_eq!(found.terminal, Some(computer.git("new")));
}

#[test]
fn the_git_picked_by_hand_is_listed_too() {
    let computer = Computer::new();
    let picked = computer.git("old");
    let found = find_programs(computer.search_path(&["new"]), Some(&picked), &[], None);
    assert_eq!(found.programs.len(), 2);
    assert_eq!(found.programs[1].path, picked);
}

#[test]
fn nothing_is_found_without_git() {
    let missing = Path::new("missing").join(GIT);
    let found = find_programs(TerminalEnv::default(), None, &[missing], None);
    assert!(found.programs.is_empty());
    assert_eq!(found.terminal, None);
}

#[test]
fn one_git_reached_by_two_paths_is_listed_once() {
    let computer = Computer::new();
    std::fs::create_dir(computer.path("links")).unwrap();
    let link = computer.git("links");
    fluxio_testkit::link_file(computer.git("new"), &link);
    if cfg!(windows) {
        // The program looks for its script by its own name.
        let script = computer.path("new/git.sh");
        std::fs::copy(script, computer.path("links/git.sh")).unwrap();
    }
    let standard = [computer.git("new")];
    let found = find_programs(computer.search_path(&["links"]), None, &standard, None);
    assert_eq!(found.programs.len(), 1);
    // The path of the terminal is kept: the file behind it changes at each update.
    assert_eq!(found.programs[0].path, link);
}

#[test]
fn the_git_of_the_app_comes_last() {
    let computer = Computer::new();
    let app = computer.path("Fluxio.app/Contents");
    assert_eq!(bundled_git(&app.join("MacOS/fluxio")), None);
    let bundled = app.join("Resources/git/bin/git");
    std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
    std::fs::write(&bundled, "").unwrap();
    let found = bundled_git(&app.join("MacOS/fluxio")).unwrap();
    assert_eq!(found, bundled);
    assert!(is_bundled(&found) && !is_bundled(&computer.git("new")));

    let last = computer.git("old");
    let env = computer.search_path(&["new"]);
    // The one of an app that has moved is not looked at.
    let found = find_programs(env, Some(&bundled), &[], Some(&last));
    let paths: Vec<_> = found.programs.into_iter().map(|git| git.path).collect();
    assert_eq!(paths, [computer.git("new"), last]);
}
