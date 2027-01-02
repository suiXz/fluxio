//! What going back before each rebase of a branch takes: the commits made since, and the ones that
//! the rebase brought.

use std::collections::HashSet;

use fluxio_core::{
    Commit, CommitId, ReadError, RebaseEnd, ReflogAction, ReflogEntry, RepositoryReader, Timestamp,
    rebase_ends,
};

use super::reset_prompt::reset_plan;
use crate::model::commits::Commits;

/// Most rebases looked at.
const MOST: usize = 20;

/// What a rebase did, in a few words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseSort {
    /// The same commits in another order.
    Moved,
    /// Commits changed where they were.
    InPlace,
    /// Commits put on others, by a name or a title.
    Onto(String),
    Pulled,
}

/// A rebase that the branch can go back before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastRebase {
    pub sort: RebaseSort,
    pub before: CommitId,
    pub time: Timestamp,
    /// The commits it replayed.
    pub count: usize,
    /// Commits made on the branch since, the newest first.
    pub since: Vec<Commit>,
    /// Merges made since, which cannot be replayed.
    pub merges: usize,
    /// Commits that the rebases brought, which leave the branch.
    pub brought: usize,
    /// Whether the remote branch has commits that leave.
    pub needs_force: bool,
    /// Where the rebases it stands for ended.
    ends: Vec<CommitId>,
}

impl PastRebase {
    /// Whether it is the rebase that ended on `id`.
    pub fn ended_on(&self, id: &CommitId) -> bool {
        self.ends.contains(id)
    }
}

/// The branch to look at.
pub struct Place<'a> {
    pub branch: &'a str,
    pub head: &'a CommitId,
    pub upstream: Option<&'a CommitId>,
    /// The other branches, to name what a rebase was on.
    pub others: &'a [(String, CommitId)],
}

/// A rebase with what it replaced.
struct Done {
    end: RebaseEnd,
    replaced: Vec<Commit>,
    brought: HashSet<CommitId>,
    moved: bool,
    ends: Vec<CommitId>,
}

/// The rebases of a branch, the last one first, that going back before would change something.
pub fn past_rebases(
    reader: &dyn RepositoryReader,
    known: &Commits,
    place: &Place<'_>,
) -> Result<Vec<PastRebase>, ReadError> {
    let entries = reader.reflog(place.branch)?.unwrap_or_default();
    let mut done: Vec<Done> = Vec::new();
    for end in rebase_ends(&entries).into_iter().take(MOST) {
        // Git drops the commits of no branch after some weeks.
        if reader.commit_details(&end.before).is_err() {
            continue;
        }
        let Some(rebase) = look(reader, known, end) else {
            continue;
        };
        match done.last_mut() {
            // A commit moved several times is one change.
            Some(last) if last.moved && rebase.moved && last.end.before == rebase.end.after => {
                last.end.before = rebase.end.before;
                last.replaced = rebase.replaced;
                last.ends.extend(rebase.ends);
            }
            _ => done.push(rebase),
        }
    }
    let starts = reader.reflog("HEAD")?.unwrap_or_default();
    let mut brought = HashSet::new();
    let mut found = Vec::new();
    for rebase in done {
        brought.extend(rebase.brought.iter().cloned());
        let sort = match rebase.brought.is_empty() {
            true if rebase.moved => RebaseSort::Moved,
            true => RebaseSort::InPlace,
            false if rebase.end.pull => RebaseSort::Pulled,
            false => RebaseSort::Onto(onto_name(reader, &starts, &rebase.end, place.others)),
        };
        found.extend(way_back(reader, known, place, rebase, &brought, sort));
    }
    Ok(found)
}

/// Nothing when the rebase only took the branch forward.
fn look(reader: &dyn RepositoryReader, known: &Commits, end: RebaseEnd) -> Option<Done> {
    let change = reset_plan(reader, known, &end.after, &end.before);
    let replaced = change.coming;
    if replaced.is_empty() {
        return None;
    }
    let brought = reset_plan(reader, known, &end.before, &end.onto).coming;
    let (was, now) = (
        line(&end.before, &replaced),
        line(&end.after, &change.leaving),
    );
    let same = was.iter().collect::<HashSet<_>>() == now.iter().collect::<HashSet<_>>();
    let whole = was.len() == replaced.len() && now.len() == change.leaving.len();
    Some(Done {
        moved: brought.is_empty() && whole && was.len() == now.len() && same && was != now,
        brought: brought.into_iter().map(|commit| commit.id).collect(),
        ends: vec![end.after.clone()],
        replaced,
        end,
    })
}

/// The date and the title of `commits` from `tip` down: a rebase gives many the same date.
fn line(tip: &CommitId, commits: &[Commit]) -> Vec<(i64, String)> {
    let find = |id: &CommitId| commits.iter().find(|commit| commit.id == *id);
    let line = std::iter::successors(find(tip), |commit| find(commit.parents.first()?));
    line.map(|commit| (commit.author.time.seconds, commit.summary.clone()))
        .collect()
}

fn way_back(
    reader: &dyn RepositoryReader,
    known: &Commits,
    place: &Place<'_>,
    rebase: Done,
    brought: &HashSet<CommitId>,
    sort: RebaseSort,
) -> Option<PastRebase> {
    let end = &rebase.end;
    let back = reset_plan(reader, known, place.head, &end.before);
    // The branch is there already.
    if back.coming.is_empty() {
        return None;
    }
    let ids = |commits: &[Commit]| -> HashSet<CommitId> {
        commits.iter().map(|commit| commit.id.clone()).collect()
    };
    let leaving = ids(&back.leaving);
    let after = reset_plan(reader, known, place.head, &end.after);
    let newer = ids(&after.leaving);
    // A rebase keeps the date of the author: a copy of an older commit is known by it.
    let replaced = rebase.replaced.iter().chain(&after.coming);
    let dates: HashSet<i64> = replaced.map(|c| c.author.time.seconds).collect();
    let is_since = |commit: &Commit| {
        let date = commit.author.time.seconds;
        newer.contains(&commit.id)
            && !brought.contains(&commit.id)
            && (date > end.time.seconds || !dates.contains(&date))
    };
    let history = known.history();
    let line = std::iter::successors(history.row_of(place.head), |row| history.first_parent(*row));
    let line = line.map(|row| known[row].clone());
    let since = line
        .take_while(|commit| leaving.contains(&commit.id))
        .filter(is_since);
    let (since, merges): (Vec<Commit>, Vec<Commit>) =
        since.partition(|commit| commit.parents.len() == 1);
    let needs_force = place.upstream.is_some_and(|upstream| {
        let gone = reset_plan(reader, known, upstream, &end.before).leaving;
        !gone.is_empty()
    });
    Some(PastRebase {
        sort,
        before: end.before.clone(),
        time: end.time,
        count: rebase.replaced.len(),
        since,
        merges: merges.len(),
        brought: leaving.intersection(brought).count(),
        needs_force,
        ends: rebase.ends,
    })
}

/// What the rebase was asked on, else a branch that is there, else the title of the commit.
fn onto_name(
    reader: &dyn RepositoryReader,
    starts: &[ReflogEntry],
    end: &RebaseEnd,
    others: &[(String, CommitId)],
) -> String {
    let start = starts.iter().find(|entry| {
        matches!(&entry.action, ReflogAction::Rebase { step, .. } if step == "start")
            && entry.new == end.onto
            && entry.time.seconds <= end.time.seconds
    });
    let asked = start.and_then(|entry| entry.text.strip_prefix("checkout "));
    let is_id = |name: &str| name.len() >= 7 && name.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(name) = asked.filter(|name| !is_id(name)) {
        return name.to_owned();
    }
    if let Some((name, _)) = others.iter().find(|(_, at)| *at == end.onto) {
        return name.clone();
    }
    match reader.commit_details(&end.onto) {
        Ok(details) => format!("{} {}", end.onto.short(), details.commit.summary),
        Err(_) => end.onto.short().to_owned(),
    }
}
