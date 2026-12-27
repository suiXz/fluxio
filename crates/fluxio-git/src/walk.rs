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

    let ends = ends(repo);
    let mut commits = Vec::new();
    let mut seen = HashSet::new();
    let mut stash_bases = Vec::new();
    for stash in stashes(repo)? {
        let Some(id) = object_id(&stash.target) else {
            continue;
        };
        if seen.insert(id) {
            let mut commit = read(repo, id, &ends)?;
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
            commits.push(read(repo, id, &ends)?);
        }
    }
    Ok(commits)
}

pub fn read_commit(repo: &gix::Repository, id: gix::ObjectId) -> Result<Commit, ReadError> {
    read(repo, id, &ends(repo))
}

/// The commits where a shallow history stops: their parents were not received.
fn ends(repo: &gix::Repository) -> Vec<gix::ObjectId> {
    let ends = repo.shallow_commits().ok().flatten();
    ends.map_or_else(Vec::new, |ends| ends.iter().copied().collect())
}

/// Reads a commit as git does: a first one where the history stops.
fn read(
    repo: &gix::Repository,
    id: gix::ObjectId,
    ends: &[gix::ObjectId],
) -> Result<Commit, ReadError> {
    let commit = repo.find_commit(id).map_err(backend)?;
    let decoded = commit.decode().map_err(backend)?;
    let summary = text(decoded.message_summary().as_ref());
    let parents = decoded.parents().filter(|_| !ends.contains(&id));
    Ok(Commit {
        id: commit_id(id),
        parents: parents.map(commit_id).collect(),
        author: signature(decoded.author().map_err(backend)?)?,
        committer: signature(decoded.committer().map_err(backend)?)?,
        summary,
    })
}
