//! Whether a passphrase opens an SSH key: SSH itself gives up after three wrong ones.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::line::{Asked, Line};
use super::memory::Answer;
use crate::process::{self, Stop};
use crate::programs::{AskProgram, TerminalEnv};

/// An alias runs a program where git finds its own ones, as its SSH on Windows.
const ALIAS: [&str; 3] = [
    "-c",
    "alias.fluxio-ssh-keygen=!ssh-keygen",
    "fluxio-ssh-keygen",
];

/// Whether `passphrase` is known to be the wrong one for the key at `path`, asked by git's SSH.
pub(super) fn is_wrong(
    git: &Path,
    env: &TerminalEnv,
    asker: &Path,
    path: &str,
    passphrase: &str,
) -> bool {
    let answer = Answer::Text(passphrase.to_owned());
    let show = move |asked: Asked| match asked.refused {
        true => drop(asked),
        false => asked.answer(answer.clone()),
    };
    let Ok(line) = Line::open(show, |_, _| true) else {
        return false;
    };
    let env = TerminalEnv {
        asker: Some(AskProgram {
            path: asker.to_owned(),
            line: line.address(),
        }),
        ..env.clone()
    };
    let mut command = process::git(git, &env, Path::new("/"));
    command.args(ALIAS).args(["-y", "-f", path]);
    let never = AtomicBool::new(false);
    let result = process::run(&mut command, None, &never, false, Stop::Kill, |_| {});
    // Without `ssh-keygen`, or for a key it cannot read, SSH is the judge.
    result.is_err_and(|failure| is_wrong_passphrase(&failure.message))
}

/// Whether OpenSSH says that a passphrase does not open its key.
pub(crate) fn is_wrong_passphrase(message: &str) -> bool {
    message.contains("incorrect passphrase supplied")
}
