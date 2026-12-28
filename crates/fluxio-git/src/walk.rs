use std::collections::VecDeque;

use fluxio_core::{Commit, ReadError};
use gix::hashtable::{HashMap, HashSet};

use crate::convert::{backend, commit_id, object_id, signature, text};
use crate::refs::{refs, stashes};

/// Every commit reachable from HEAD, branches, remotes and tags, plus stash commits (first parent only).
///
/// The ones of `known`, read before with all their parents, are not read again.
pub fn commits(repo: &gix::Repository, known: Vec<Commit>) -> Result<Vec<Commit>, ReadError> {
    let tips = refs(repo)?;
    let tips = tips
        .iter()
        .filter(|r| r.kind != fluxio_core::RefKind::Stash)
        .filter_map(|r| object_id(&r.target));
    let mut next: VecDeque<gix::ObjectId> = tips.collect();
    next.extend(repo.head_id().ok().map(gix::Id::detach));

    let ends = ends(repo);
    // A commit without a parent may be where a shallow history stopped then.
    let mut known: HashMap<gix::ObjectId, Commit> = known
        .into_iter()
        .filter(|commit| !commit.parents.is_empty())
        .filter_map(|commit| Some((object_id(&commit.id)?, commit)))
        .filter(|(id, _)| !ends.contains(id))
        .collect();

    let mut commits = Vec::with_capacity(known.len());
    let mut listed = HashSet::default();
    for stash in stashes(repo)? {
        let Some(id) = object_id(&stash.target) else {
            continue;
        };
        if listed.insert(id) {
            let mut commit = read(repo, id, &ends)?;
            commit.parents.truncate(1);
            next.extend(commit.parents.first().and_then(object_id));
            commits.push(commit);
        }
    }

    let mut seen = HashSet::default();
    while let Some(id) = next.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        let commit = match known.remove(&id) {
            Some(commit) => commit,
            None => read(repo, id, &ends)?,
        };
        next.extend(commit.parents.iter().filter_map(object_id));
        if listed.insert(id) {
            commits.push(commit);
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
