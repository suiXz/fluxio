//! The commits an interactive rebase would replay, read from the repository.

use fluxio_core::{CommitId, ReadError, RebasePlan, RebaseStep};

use crate::convert::{backend, commit_id, object_id, text};

/// Follows the first parents of HEAD down to `base`; a merge on the way stops it.
pub fn plan(repo: &gix::Repository, base: &CommitId) -> Result<RebasePlan, ReadError> {
    let wanted = object_id(base).ok_or_else(|| ReadError::CommitNotFound(base.clone()))?;
    let mut id = repo.head_id().map_err(backend)?.detach();
    let mut steps = Vec::new();
    while id != wanted {
        let commit = repo.find_commit(id).map_err(backend)?;
        let decoded = commit.decode().map_err(backend)?;
        let parents: Vec<gix::ObjectId> = decoded.parents().collect();
        if parents.len() > 1 {
            return Err(ReadError::MergeInRange(commit_id(id)));
        }
        let summary = text(decoded.message_summary().as_ref());
        let message = text(decoded.message.as_ref());
        steps.push(RebaseStep::new(commit_id(id), summary, message));
        match parents.first() {
            Some(parent) => id = *parent,
            None => return Err(ReadError::NotAncestor(base.clone())),
        }
    }
    Ok(RebasePlan::new(base.clone(), steps))
}

/// Quotes a value for the shell git hands its editor and `exec` lines to.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}
