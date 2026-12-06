use std::collections::HashSet;

use fluxio_core::{Commit, ReadError};

use crate::convert::{backend, commit_id, object_id, signature, text};
use crate::refs::{refs, stashes};

/// Every commit reachable from HEAD, branches, remotes and tags, plus stash commits (first parent only).
pub fn commits(repo: &gix::Repository) -> Result<Vec<Commit>, ReadError> {
    let mut tips: Vec<gix::ObjectId> = refs(repo)?
        .iter()
        .filter(|r| r.kind != fluxio_core::RefKind::Stash)
        .filter_map(|r| object_id(&r.target))
        .collect();
    if let Ok(head) = repo.head_id() {
        tips.push(head.detach());
    }

    let mut commits = Vec::new();
    let mut seen = HashSet::new();
    let mut stash_bases = Vec::new();
    for stash in stashes(repo)? {
        let Some(id) = object_id(&stash.target) else {
            continue;
        };
        if seen.insert(id) {
            let mut commit = read_commit(repo, id)?;
            commit.parents.truncate(1);
            if let Some(base) = commit.parents.first().and_then(object_id) {
                stash_bases.push(base);
            }
            commits.push(commit);
        }
    }
    tips.extend(stash_bases);
    if tips.is_empty() {
        return Ok(commits);
    }

    for info in repo.rev_walk(tips).all().map_err(backend)? {
        let info = info.map_err(backend)?;
        let id = info.id().detach();
        if seen.insert(id) {
            commits.push(read_commit(repo, id)?);
        }
    }
    Ok(commits)
}

pub fn read_commit(repo: &gix::Repository, id: gix::ObjectId) -> Result<Commit, ReadError> {
    let commit = repo.find_commit(id).map_err(backend)?;
    let decoded = commit.decode().map_err(backend)?;
    let summary = text(decoded.message_summary().as_ref());
    Ok(Commit {
        id: commit_id(id),
        parents: decoded.parents().map(commit_id).collect(),
        author: signature(decoded.author().map_err(backend)?)?,
        committer: signature(decoded.committer().map_err(backend)?)?,
        summary,
    })
}
