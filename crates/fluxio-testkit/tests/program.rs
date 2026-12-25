use std::process::Command;

use fluxio_testkit::{file_url, git, program, real_path};

#[test]
fn a_script_is_a_program_that_gets_its_arguments_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let path = program(&dir.path().join("say"), r#"printf '%s|' "$@"; exit 3"#);
    let args = [
        "two words",
        "%(refname)",
        "é \"quoted\"",
        "a^b",
        "/refs/a",
        "",
    ];
    let output = Command::new(path).args(args).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert_eq!(said, format!("{}|", args.join("|")));
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn an_address_leads_git_to_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = real_path(dir.path());
    git(&folder, &["init", "-q", "--bare", "a.git"]);
    let address = file_url(&folder.join("a.git"));
    git(&folder, &["ls-remote", &address]);
    // A script that starts git changes nothing to it.
    let git = program(&folder.join("git-for-tests"), r#"exec git "$@""#);
    let output = Command::new(git).args(["ls-remote", &address]).output();
    let output = output.unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
}
