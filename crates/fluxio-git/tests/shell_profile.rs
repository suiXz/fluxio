//! The user's profile is read on macOS and Linux only: Windows gives its search path to every program.
#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

use fluxio_git::programs::{TerminalEnv, shell_env};

/// A shell of `tests/programs/shells`.
fn shell(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs/shells")
        .join(name)
}

#[test]
fn the_environment_is_read_among_what_the_profile_prints() {
    let env = shell_env(&shell("noisy"), Duration::from_secs(10));
    assert_eq!(env.path, Some("/from/profile:/usr/bin".into()));
    assert_eq!(env.ssh_agent, Some("/agent/socket".into()));
}

#[test]
fn a_program_the_profile_leaves_behind_holds_nothing_back() {
    let env = shell_env(&shell("leaves_a_program"), Duration::from_secs(10));
    assert_eq!(env.path, Some("/from/profile:/usr/bin".into()));
}

#[test]
fn a_shell_that_never_answers_is_given_up() {
    let start = Instant::now();
    let env = shell_env(&shell("hangs"), Duration::from_millis(300));
    assert_eq!(env, TerminalEnv::default());
    assert!(start.elapsed() < Duration::from_secs(5));
}
