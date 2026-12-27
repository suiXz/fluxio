//! The files of old commits that a clone left on the server, and how they come.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use fluxio_core::ReadError;
use gix::ObjectId;

use crate::actions::GitFailure;
use crate::convert::backend;
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;
use crate::server;

/// The remote that has the files left out; nothing in a repository that has them all.
pub fn promisor(repo: &gix::Repository) -> Option<String> {
    let settings = repo.config_snapshot();
    let mut names = repo.remote_names().into_iter();
    let name = names.find(|name| {
        let key = |end: &str| format!("remote.{name}.{end}");
        settings.boolean(key("promisor").as_str()) == Some(true)
            || settings
                .string(key("partialclonefilter").as_str())
                .is_some()
    });
    name.map(|name| name.to_string())
}

/// Whether the repository was cloned without all its files, which git gets when they are asked for.
pub fn is_partial_clone(common_dir: &Path) -> bool {
    gix::open(common_dir).is_ok_and(|repo| promisor(&repo).is_some())
}

/// The ones of these files that are not here, in a repository that left some on the server.
pub fn missing(repo: &gix::Repository, ids: impl IntoIterator<Item = ObjectId>) -> Vec<ObjectId> {
    let mut seen = HashSet::new();
    let absent = |id: &ObjectId| !repo.has_object(*id) && seen.insert(*id);
    let missing: Vec<_> = ids.into_iter().filter(absent).collect();
    match missing.is_empty() || promisor(repo).is_none() {
        true => Vec::new(),
        false => missing,
    }
}

/// Fails when one of these files has to come from the server first; names them all at once.
pub fn need(
    repo: &gix::Repository,
    ids: impl IntoIterator<Item = ObjectId>,
) -> Result<(), ReadError> {
    let missing = missing(repo, ids);
    if missing.is_empty() {
        return Ok(());
    }
    Err(ReadError::NotReceived {
        files: missing.iter().map(ObjectId::to_string).collect(),
        why: String::new(),
    })
}

/// The content of a file, once it is here.
pub fn blob(repo: &gix::Repository, id: ObjectId) -> Result<Vec<u8>, ReadError> {
    need(repo, [id])?;
    Ok(repo.find_blob(id).map_err(backend)?.take_data())
}

/// The files still on the server that a commit of a branch, a tag or a stash has.
pub fn all_missing(
    program: &Path,
    env: &TerminalEnv,
    root: &Path,
    cancelled: &AtomicBool,
) -> Result<Vec<String>, GitFailure> {
    let mut command = process::git(program, env, root);
    command.args(["rev-list", "--objects", "--no-object-names"]);
    command.args(["--missing=print", "--all", "HEAD"]);
    let [_, objects] = process::run(&mut command, None, cancelled, true, Stop::Kill, |_| {})?;
    let missing = objects.lines().filter_map(|line| line.strip_prefix('?'));
    Ok(missing.map(str::to_owned).collect())
}

/// Receives these files, named by their ids, from the server that has them.
pub fn receive(
    program: &Path,
    env: &TerminalEnv,
    root: &Path,
    files: &[String],
    cancelled: &AtomicBool,
) -> Result<(), GitFailure> {
    let repo = gix::open(root).ok();
    let Some(remote) = repo.as_ref().and_then(promisor) else {
        return Ok(());
    };
    let env = TerminalEnv {
        english: true,
        ..env.clone()
    };
    let mut command = process::git(program, &env, root);
    // As git itself does for one file: nothing to compare with the server, and no ref to move.
    command.args(["-c", "fetch.negotiationAlgorithm=noop", "fetch"]);
    command.args(["--no-tags", "--no-write-fetch-head"]);
    command.args(["--recurse-submodules=no", "--filter=blob:none"]);
    command.args(["--stdin", "--", &remote]);
    let wanted: String = files.iter().map(|id| format!("{id}\n")).collect();
    let input = Some(wanted.into_bytes());
    let ran = process::run(&mut command, input, cancelled, false, Stop::Ask, |_| {});
    ran.map(drop).map_err(|mut failure| {
        if failure.problem.is_none() {
            failure.problem = server::explain(&failure.message, false);
        }
        failure
    })
}

/// Whether git could not get a file that it needed.
pub(crate) fn lacked_files(message: &str) -> bool {
    message.contains("from promisor remote")
}
