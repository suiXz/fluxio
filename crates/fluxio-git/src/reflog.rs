//! Reads the reflog of HEAD and of the branches.

use fluxio_core::{ReadError, ReflogAction, ReflogEntry, Timestamp};
use gix::bstr::ByteSlice;

use crate::convert::{backend, commit_id, text};

/// Moves of `HEAD` or of a branch, newest first; `None` when git keeps no reflog for it.
pub fn reflog(repo: &gix::Repository, name: &str) -> Result<Option<Vec<ReflogEntry>>, ReadError> {
    let head;
    let reference;
    let mut platform = if name == "HEAD" {
        head = repo.head().map_err(backend)?;
        head.log_iter()
    } else {
        reference = match find(repo, name)? {
            Some(reference) => reference,
            None => return Ok(None),
        };
        reference.log_iter()
    };
    let Some(lines) = platform.rev().map_err(backend)? else {
        return Ok(None);
    };
    let mut entries = Vec::new();
    for line in lines {
        // Like git, skip a line that cannot be read instead of failing the whole log.
        let Ok(line) = line else {
            continue;
        };
        let message = text(line.message.as_bytes());
        let (action, useful) = ReflogAction::parse(&message);
        let time = line.signature.time;
        entries.push(ReflogEntry {
            selector: format!("{name}@{{{}}}", entries.len()),
            old: (!line.previous_oid.is_null()).then(|| commit_id(line.previous_oid)),
            new: commit_id(line.new_oid),
            time: Timestamp {
                seconds: time.seconds,
                offset_minutes: time.offset / 60,
            },
            action,
            text: useful,
            message,
        });
    }
    Ok((!entries.is_empty()).then_some(entries))
}

/// `HEAD`, then the local branches, then the remote ones, each only if it has a reflog.
pub fn reflog_names(repo: &gix::Repository) -> Result<Vec<String>, ReadError> {
    let mut names = Vec::new();
    if has_entries(repo.head().map_err(backend)?.log_iter()) {
        names.push("HEAD".to_owned());
    }
    let platform = repo.references().map_err(backend)?;
    for prefix in ["refs/heads/", "refs/remotes/"] {
        let mut found = Vec::new();
        for reference in platform.prefixed(prefix).map_err(backend)? {
            let Ok(reference) = reference else {
                continue;
            };
            let full_name = text(reference.name().as_bstr());
            let Some(short) = full_name.strip_prefix(prefix) else {
                continue;
            };
            if short.ends_with("/HEAD") {
                continue;
            }
            if has_entries(reference.log_iter()) {
                found.push(short.to_owned());
            }
        }
        found.sort();
        names.append(&mut found);
    }
    Ok(names)
}

/// The local branch of that name, else the remote one.
fn find<'repo>(
    repo: &'repo gix::Repository,
    name: &str,
) -> Result<Option<gix::Reference<'repo>>, ReadError> {
    for prefix in ["refs/heads/", "refs/remotes/"] {
        let full_name = format!("{prefix}{name}");
        let found = repo
            .try_find_reference(full_name.as_str())
            .map_err(backend)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

fn has_entries(mut platform: gix::refs::file::log::iter::Platform<'_, '_>) -> bool {
    match platform.rev() {
        Ok(Some(mut lines)) => lines.next().is_some(),
        _ => false,
    }
}
