use std::collections::BinaryHeap;
use std::time::{Duration, Instant};

use fluxio_core::{Commit, CommitId, CommitTexts, History, Listing, ReadError, RefKind};
use gix::commitgraph::{Graph, Position};
use gix::hashtable::HashMap;
use gix::objs::commit::ref_iter::Token;
use gix::prelude::FindExt;

use crate::convert::{backend, commit_id, object_id, signature, text};
use crate::refs::{refs, stashes};

/// When the most recent commits are given, while the others are still being read.
#[derive(Clone, Copy, Debug)]
pub struct FirstPart {
    /// Commits read before that, at least: half of them are given, as the last ones may move.
    pub commits: usize,
    pub after: Duration,
}

impl Default for FirstPart {
    fn default() -> Self {
        Self {
            commits: 2_000,
            after: Duration::from_millis(120),
        }
    }
}

/// Every commit reachable from HEAD, branches, remotes and tags, plus stash commits (first parent only).
///
/// The ones of `known`, a history read before, are not read again. `first` hears of the most recent
/// ones at the time that `part` says.
pub fn history(
    repo: &gix::Repository,
    known: Option<&History>,
    part: FirstPart,
    first: &mut dyn FnMut(History),
) -> Result<History, ReadError> {
    let index = repo.commit_graph_if_enabled().ok().flatten();
    if let Some(index) = index
        && let Ok(history) = Walk::new(repo, known, Some(&index)).run(part, first)
    {
        return Ok(history);
    }
    // Without the index of git, or when it is damaged.
    Walk::new(repo, known, None).run(part, first)
}

/// Where a commit is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In the index of git, the file commit-graph: parents and dates are quick to read there.
    Index(Position),
    Object(gix::ObjectId),
}

/// Goes down the history, the most recent commits first.
struct Walk<'a> {
    repo: &'a gix::Repository,
    known: Option<&'a History>,
    index: Option<&'a Graph>,
    ends: Vec<gix::ObjectId>,
    listing: Listing,
    /// Numbers of the commits of the index, by position.
    indexed: Vec<u32>,
    /// Numbers of the others.
    numbers: HashMap<gix::ObjectId, u32>,
    /// Commits to describe, by date.
    next: BinaryHeap<(i64, u32)>,
    /// Their parents, or their place in the index.
    parents: std::collections::HashMap<u32, Parents>,
    /// The other parents of each stash that nothing else leads to; stashes are named first.
    stashes: Vec<Option<Vec<gix::ObjectId>>>,
    buffer: Vec<u8>,
}

enum Parents {
    Index(Position),
    Ids(Vec<gix::ObjectId>),
}

const NO_NUMBER: u32 = u32::MAX;

impl<'a> Walk<'a> {
    fn new(
        repo: &'a gix::Repository,
        known: Option<&'a History>,
        index: Option<&'a Graph>,
    ) -> Self {
        let indexed = index.map_or(0, |index| index.num_commits() as usize);
        Self {
            repo,
            known,
            index,
            ends: ends(repo),
            listing: Listing::default(),
            indexed: vec![NO_NUMBER; indexed],
            numbers: HashMap::default(),
            next: BinaryHeap::new(),
            parents: std::collections::HashMap::new(),
            stashes: Vec::new(),
            buffer: Vec::new(),
        }
    }

    fn run(
        mut self,
        part: FirstPart,
        first: &mut dyn FnMut(History),
    ) -> Result<History, ReadError> {
        let start = Instant::now();
        for stash in stashes(self.repo)? {
            if let Some(id) = object_id(&stash.target) {
                self.name_stash(id)?;
            }
        }
        let refs = refs(self.repo)?;
        let tips = refs.iter().filter(|r| r.kind != RefKind::Stash);
        let tips = tips.filter_map(|r| object_id(&r.target));
        for id in tips.chain(self.repo.head_id().ok().map(gix::Id::detach)) {
            self.refer(self.place(id))?;
        }

        let (mut count, mut told) = (0, false);
        let mut numbers = Vec::new();
        while let Some((time, number)) = self.next.pop() {
            numbers.clear();
            match self.parents.remove(&number) {
                Some(Parents::Index(position)) => {
                    let index = self.index.into_iter();
                    for parent in index.flat_map(|index| index.commit_at(position).iter_parents()) {
                        numbers.push(self.refer(Place::Index(parent.map_err(backend)?))?);
                    }
                }
                Some(Parents::Ids(ids)) => {
                    for id in ids {
                        numbers.push(self.refer(self.place(id))?);
                    }
                }
                None => {}
            }
            self.listing.describe(number, time, &numbers);
            count += 1;
            let is_due = count % 256 == 0 && count >= part.commits;
            if is_due && !told && start.elapsed() >= part.after && !self.next.is_empty() {
                told = true;
                first(History::most_recent(&self.listing, count / 2));
            }
        }
        Ok(History::new(&self.listing))
    }

    fn place(&self, id: gix::ObjectId) -> Place {
        let position = self.index.and_then(|index| index.lookup(id));
        position.map_or(Place::Object(id), Place::Index)
    }

    fn number_at(&mut self, place: Place) -> &mut u32 {
        match place {
            Place::Index(position) => &mut self.indexed[position.0 as usize],
            Place::Object(id) => self.numbers.entry(id).or_insert(NO_NUMBER),
        }
    }

    fn name(&mut self, place: Place, id: &gix::oid) -> u32 {
        let mut hex = gix::hash::Kind::hex_buf();
        let number = self.listing.name(id.hex_to_buf(&mut hex));
        *self.number_at(place) = number;
        number
    }

    /// Keeps only the first parent, unless something else leads to the stash.
    fn name_stash(&mut self, id: gix::ObjectId) -> Result<(), ReadError> {
        let place = self.place(id);
        if *self.number_at(place) != NO_NUMBER {
            return Ok(());
        }
        let (time, mut parents) = self.read(id)?;
        let number = self.name(place, &id);
        self.stashes
            .push(Some(parents.split_off(parents.len().min(1))));
        self.listing.cut(number);
        self.parents.insert(number, Parents::Ids(parents));
        self.next.push((time, number));
        Ok(())
    }

    /// The number of a commit that something leads to; it is described in its turn.
    fn refer(&mut self, place: Place) -> Result<u32, ReadError> {
        let number = *self.number_at(place);
        if number != NO_NUMBER {
            let others = self.stashes.get_mut(number as usize).and_then(Option::take);
            for parent in others.into_iter().flatten() {
                self.refer(self.place(parent))?;
            }
            return Ok(number);
        }
        let (time, parents, number) = match (place, self.index) {
            (Place::Index(position), Some(index)) => {
                let commit = index.commit_at(position);
                let time = commit.committer_timestamp() as i64;
                let number = self.name(place, commit.id());
                (time, Parents::Index(position), number)
            }
            (Place::Object(id), _) => {
                let (time, parents) = self.read(id)?;
                (time, Parents::Ids(parents), self.name(place, &id))
            }
            (Place::Index(_), None) => return Ok(NO_NUMBER),
        };
        self.parents.insert(number, parents);
        self.next.push((time, number));
        Ok(number)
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
