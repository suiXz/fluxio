use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use fluxio_git::identity::{Identity, UserConfig};
use fluxio_git::programs::TerminalEnv;

/// A git whose user settings are the file `config`, never those of this computer.
fn git_with(dir: &Path, config: &str) -> (UserConfig, PathBuf) {
    let file = dir.join("config");
    std::fs::write(&file, config).unwrap();
    let program = dir.join("git-for-tests");
    let script = format!(
        "#!/bin/sh\nunset GIT_CONFIG_COUNT\nGIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL='{}' exec git \"$@\"\n",
        file.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = TerminalEnv::default();
    (UserConfig { program, env }, file)
}

fn alice() -> Identity {
    Identity {
        name: "Alice Martin".into(),
        email: "alice@example.com".into(),
    }
}

#[test]
fn a_new_git_has_no_identity_until_one_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let (git, _) = git_with(dir.path(), "[core]\n\teditor = vim\n");
    assert_eq!(git.identity(), Identity::default());
    assert!(!git.identity().is_complete());
    git.set_identity(&alice()).unwrap();
    assert_eq!(git.identity(), alice());
    assert!(git.identity().is_complete());
}

#[test]
fn only_what_changes_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let before = "# mine\n[user]\n\tname = Alice Martin\n\temail = old@example.com\n";
    let (git, file) = git_with(dir.path(), before);
    let blank = Identity::default();
    git.set_identity(&blank).unwrap();
    git.set_identity(&git.identity()).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    git.set_identity(&alice()).unwrap();
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after, before.replace("old@", "alice@"));
}

#[test]
fn a_name_that_looks_like_an_option_is_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let (git, _) = git_with(dir.path(), "");
    let odd = Identity {
        name: "--unset".into(),
        email: "é \"quoted\" <x>".into(),
    };
    git.set_identity(&odd).unwrap();
    assert_eq!(git.identity(), odd);
}

#[test]
fn settings_that_cannot_be_written_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (git, file) = git_with(dir.path(), "");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(git.set_identity(&alice()).is_err());
}
