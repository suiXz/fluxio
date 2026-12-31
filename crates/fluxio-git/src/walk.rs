use fluxio_core::{Commit, CommitId, CommitTexts, History, Listing, ReadError, RefKind};
use gix::hashtable::HashMap;
use gix::objs::commit::ref_iter::Token;
use gix::prelude::FindExt;

use crate::convert::{backend, commit_id, object_id, signature, text};
use crate::refs::{refs, stashes};

/// Every commit reachable from HEAD, branches, remotes and tags, plus stash commits (first parent only).
///
/// The ones of `known`, a history read before, are not read again.
pub fn history(repo: &gix::Repository, known: Option<&History>) -> Result<History, ReadError> {
    let mut walk = Walk {
        repo,
        known,
        ends: ends(repo),
        listing: Listing::default(),
        ids: Vec::new(),
        numbers: HashMap::default(),
        stashes: Vec::new(),
        buffer: Vec::new(),
    };
    for stash in stashes(repo)? {
        if let Some(id) = object_id(&stash.target) {
            walk.name(id);
        }
    }
    walk.stashes = vec![Stash::Alone; walk.ids.len()];
    let refs = refs(repo)?;
    let tips = refs.iter().filter(|r| r.kind != RefKind::Stash);
    let tips = tips.filter_map(|r| object_id(&r.target));
    for id in tips.chain(repo.head_id().ok().map(gix::Id::detach)) {
        walk.refer(id)?;
    }
    walk.run()?;
    Ok(History::new(&walk.listing))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stash {
    Alone,
    /// Another commit or a ref leads to it too: all its parents are in the history.
    Reached,
}

/// Goes down the history, level by level: commits are read in the order they are named.
struct Walk<'a> {
    repo: &'a gix::Repository,
    known: Option<&'a History>,
    ends: Vec<gix::ObjectId>,
    listing: Listing,
    ids: Vec<gix::ObjectId>,
    numbers: HashMap<gix::ObjectId, u32>,
    /// The first commits named.
    stashes: Vec<Stash>,
    buffer: Vec<u8>,
}

impl Walk<'_> {
    fn name(&mut self, id: gix::ObjectId) -> u32 {
        *self.numbers.entry(id).or_insert_with(|| {
            self.ids.push(id);
            self.listing.name(&id.to_hex().to_string())
        })
    }

    /// Names a commit that something else than a stash leads to.
    fn refer(&mut self, id: gix::ObjectId) -> Result<u32, ReadError> {
        let number = self.name(id);
        if self.stashes.get(number as usize) == Some(&Stash::Alone) {
            self.stashes[number as usize] = Stash::Reached;
            for parent in self.read(id)?.1 {
                self.refer(parent)?;
            }
        }
        Ok(number)
    }

    fn run(&mut self) -> Result<(), ReadError> {
        let mut numbers = Vec::new();
        let mut number = 0;
        while let Some(&id) = self.ids.get(number) {
            let (time, parents) = self.read(id)?;
            if number < self.stashes.len() {
                let base = parents.first().map(|base| self.refer(*base)).transpose()?;
                self.listing.describe_cut(time, base.as_slice());
            } else {
                numbers.clear();
                for parent in parents {
                    numbers.push(self.refer(parent)?);
                }
                self.listing.describe(time, &numbers);
            }
            number += 1;
        }
        Ok(())
    }

    /// The date and the parents of a commit; what it says is left aside.
    fn read(&mut self, id: gix::ObjectId) -> Result<(i64, Vec<gix::ObjectId>), ReadError> {
        let is_end = self.ends.contains(&id);
        if let Some(known) = self.known.filter(|_| !is_end)
            && let Some(row) = known.row_of(&commit_id(id))
            // A commit without a parent may be where a shallow history stopped then.
            && !known.parents(row).is_empty()
            && !known.is_cut(row)
        {
            let parents = known.parents(row).iter();
            let parents = parents.filter_map(|n| object_id(&known.id(*n as usize)));
            return Ok((known.time(row), parents.collect()));
        }
        let tokens = self.repo.objects.find_commit_iter(&id, &mut self.buffer);
        let (mut time, mut parents) = (0, Vec::new());
        for token in tokens.map_err(backend)? {
            match token.map_err(backend)? {
                Token::Parent { id } => parents.push(id),
                Token::Committer { signature } => {
                    time = signature.seconds();
                    break;
                }
                _ => {}
            }
        }
        if is_end {
            parents.clear();
        }
        Ok((time, parents))
    }
}

/// Reads what commits say.
pub struct Texts(pub gix::ThreadSafeRepository);

impl CommitTexts for Texts {
    fn read(&self, ids: &[CommitId]) -> Vec<Result<Commit, ReadError>> {
        let repo = self.0.to_thread_local();
        let commit = |id: &CommitId| {
            let found = object_id(id).ok_or_else(|| ReadError::CommitNotFound(id.clone()))?;
            read(&repo, found, &[])
        };
        ids.iter().map(commit).collect()
    }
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
