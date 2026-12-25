//! What the tests share, on every system.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DEMO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/make-demo-repo.sh"
);

/// Runs git without the settings of this computer, and gives what it says.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

/// Builds the demo repository under `parent/fixture` and returns `parent/fixture/demo`.
pub fn make_demo(parent: &Path) -> PathBuf {
    let target = parent.join("fixture");
    let status = Command::new(bash())
        .arg(slashed(Path::new(DEMO)))
        .arg(slashed(&target))
        .stdout(Stdio::null())
        .status()
        .expect("run demo script");
    assert!(status.success(), "demo script failed");
    target.join("demo")
}

/// The shell that runs the scripts. On Windows it is the one of git: `bash` alone may be WSL's.
pub fn bash() -> PathBuf {
    if !cfg!(windows) {
        return "bash".into();
    }
    let said = Command::new("git").arg("--exec-path").output();
    let said = String::from_utf8(said.expect("run git").stdout).expect("a readable path");
    let folders = Path::new(said.trim()).ancestors();
    folders
        .map(|folder| folder.join("bin/bash.exe"))
        .find(|bash| bash.is_file())
        .expect("the bash of Git for Windows")
}

/// Makes a program of a shell script, and returns its path: Windows gives it an extension.
pub fn program(path: &Path, script: &str) -> PathBuf {
    if cfg!(windows) {
        return program_beside_script(path, script);
    }
    std::fs::write(path, format!("#!/bin/sh\n{script}\n")).expect("write the script");
    make_executable(path);
    path.to_path_buf()
}

/// Windows starts no script: a program next to it does, with the shell its first line names.
fn program_beside_script(path: &Path, script: &str) -> PathBuf {
    let text = format!("#!{}\n{script}\n", bash().display());
    std::fs::write(path.with_extension("sh"), text).expect("write the script");
    let program = path.with_extension(std::env::consts::EXE_EXTENSION);
    std::fs::copy(run_script(), &program).expect("copy the program");
    program
}

/// `run-script`, built with the tests of this package.
fn run_script() -> PathBuf {
    let name = format!("run-script{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().expect("the path of the test");
    let folders = test.ancestors().skip(1);
    folders
        .map(|folder| folder.join(&name))
        .find(|program| program.is_file())
        .expect("no run-script: run `cargo build -p fluxio-testkit`")
}

#[cfg(unix)]
pub fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(path, mode).expect("make it executable");
}

/// Git runs hooks from their first line there.
#[cfg(not(unix))]
pub fn make_executable(_: &Path) {}

/// Links to a file.
pub fn link_file(target: impl AsRef<Path>, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("make a link");
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(target, link).expect("make a link");
}

/// The full path without links, as Fluxio writes it.
pub fn real_path(path: &Path) -> PathBuf {
    dunce::canonicalize(path).expect("an existing path")
}

/// A path as git and its shell read it everywhere.
pub fn slashed(path: &Path) -> String {
    let path = path.display().to_string();
    match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path,
    }
}

/// The address of a folder.
pub fn file_url(folder: &Path) -> String {
    let path = slashed(folder);
    match path.starts_with('/') {
        true => format!("file://{path}"),
        false => format!("file:///{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::program_beside_script;

    /// Only Windows needs it: every system checks it, so that nobody breaks it unseen.
    #[test]
    fn a_program_runs_the_script_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"printf '%s|' "$@"; exit 3"#;
        let program = program_beside_script(&dir.path().join("say"), script);
        let args = ["two words", "/refs/a:b", ""];
        let output = std::process::Command::new(program).args(args).output();
        let output = output.unwrap();
        assert_eq!(output.stdout, b"two words|/refs/a:b||");
        assert_eq!(output.status.code(), Some(3));
    }
}
