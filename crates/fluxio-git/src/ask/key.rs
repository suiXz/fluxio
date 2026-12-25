//! `ssh-keygen`, which says whether a passphrase opens a key: SSH itself gives up after three
//! wrong ones.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::line::{Asked, Line};
use super::memory::Answer;
use crate::actions::GitFailure;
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
    let result = ssh_keygen(git, env, Some((asker, passphrase)), &["-y", "-f", path]);
    // Without `ssh-keygen`, or for a key it cannot read, SSH is the judge.
    result.is_err_and(|failure| is_wrong_passphrase(&failure.message))
}

/// What `ssh-keygen` prints; when it asks for a passphrase, `asker` passes the one given with it.
pub(crate) fn ssh_keygen(
    git: &Path,
    env: &TerminalEnv,
    passphrase: Option<(&Path, &str)>,
    args: &[&str],
) -> Result<String, GitFailure> {
    let mut env = env.clone();
    let line = match passphrase {
        Some((asker, passphrase)) => {
            let answer = Answer::Text(passphrase.to_owned());
            let show = move |asked: Asked| match asked.refused {
                true => drop(asked),
                false => asked.answer(answer.clone()),
            };
            let line = Line::open(show, |_, _| true).map_err(|err| GitFailure {
                message: err.to_string(),
                ..Default::default()
            })?;
            env.asker = Some(AskProgram {
                path: asker.to_owned(),
                line: line.address(),
            });
            Some(line)
        }
        None => None,
    };
    let mut command = process::git(git, &env, Path::new("/"));
    command.args(ALIAS).args(args);
    let never = AtomicBool::new(false);
    let result = process::run(&mut command, None, &never, true, Stop::Kill, |_| {});
    drop(line);
    result.map(|[_, printed]| printed)
}

/// Whether OpenSSH says that a passphrase does not open its key.
pub(crate) fn is_wrong_passphrase(message: &str) -> bool {
    message.contains("incorrect passphrase supplied")
}
