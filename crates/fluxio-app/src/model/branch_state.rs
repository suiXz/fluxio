//! How far local branches are from the remote ones they follow.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use fluxio_core::{Commit, CommitId, GitRef, Head, RefKind, Tracking};

/// A local branch, compared with the remote one it follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchState {
    pub tracking: Tracking,
    /// Whether the followed branch exists.
    pub on_remote: bool,
    /// Commits the remote does not have; for a branch that follows none, only known for HEAD.
    pub ahead: usize,
    pub behind: usize,
}

const OURS: u8 = 1;
const THEIRS: u8 = 2;

/// State of each local branch, by name. `commits` come in display order.
pub fn branch_states(
    tracking: Vec<Tracking>,
    refs: &[GitRef],
    head: &Head,
    commits: &[Commit],
) -> HashMap<String, BranchState> {
    let history = History::new(commits);
    let targets: HashMap<&str, &CommitId> = refs
        .iter()
        .map(|r| (r.full_name.as_str(), &r.target))
        .collect();
    let remotes = refs.iter();
    let remotes = remotes.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
    let remotes: Vec<&CommitId> = remotes.map(|r| &r.target).collect();
    let state = |tracking: Tracking| {
        let local = targets.get(format!("refs/heads/{}", tracking.branch).as_str());
        let upstream = tracking.upstream.as_ref();
        let upstream = upstream.and_then(|u| targets.get(u.full_name.as_str()));
        let is_head = matches!(head, Head::Branch { name, .. } if *name == tracking.branch);
        let (ahead, behind) = match (local, upstream) {
            (Some(local), Some(upstream)) => history.divergence(local, &[upstream]),
            (Some(local), None) if is_head => (history.divergence(local, &remotes).0, 0),
            _ => (0, 0),
        };
        BranchState {
            on_remote: upstream.is_some(),
            tracking,
            ahead,
            behind,
        }
    };
    let states = tracking.into_iter().map(state);
    states.map(|s| (s.tracking.branch.clone(), s)).collect()
}

/// Commits by position: children come before their parents.
pub struct History<'a> {
    commits: &'a [Commit],
    index: HashMap<&'a CommitId, usize>,
}

impl<'a> History<'a> {
    pub fn new(commits: &'a [Commit]) -> Self {
        let index = commits.iter().enumerate().map(|(i, c)| (&c.id, i));
        Self {
            commits,
            index: index.collect(),
        }
    }

    /// Commits only `ours` has, then commits only `theirs` have; stops at the ones they share.
    pub fn divergence(&self, ours: &CommitId, theirs: &[&CommitId]) -> (usize, usize) {
        let place = |id: &CommitId| self.index.get(id).copied();
        let mut walk = Walk::new(self.commits, place, &[ours], theirs);
        let (mut ahead, mut behind) = (0, 0);
        while !walk.is_over() {
            match walk.step() {
                Some((_, OURS)) => ahead += 1,
                Some((_, THEIRS)) => behind += 1,
                _ => {}
            }
        }
        (ahead, behind)
    }
}

/// Rows of the commits that `ours` have and `theirs` do not, in order. `commits` come in display
/// order, at the rows that `place` gives; only the ones above the commits they share are read.
pub fn own_rows(
    commits: &[Commit],
    place: impl Fn(&CommitId) -> Option<usize>,
    ours: &[&CommitId],
    theirs: &[&CommitId],
) -> Vec<usize> {
    let mut walk = Walk::new(commits, place, ours, theirs);
    let mut own = Vec::new();
    while walk.ours_left > 0 {
        own.extend(walk.step().filter(|(_, side)| *side == OURS).map(|s| s.0));
    }
    own
}

/// Goes down two histories at once, children before their parents.
struct Walk<'a, P> {
    commits: &'a [Commit],
    place: P,
    sides: HashMap<usize, u8>,
    queue: BinaryHeap<Reverse<usize>>,
    /// Queued commits that only one side has, as far as is known.
    ours_left: usize,
    theirs_left: usize,
}

impl<'a, P: Fn(&CommitId) -> Option<usize>> Walk<'a, P> {
    fn new(commits: &'a [Commit], place: P, ours: &[&CommitId], theirs: &[&CommitId]) -> Self {
        let mut walk = Self {
            commits,
            place,
            sides: HashMap::new(),
            queue: BinaryHeap::new(),
            ours_left: 0,
            theirs_left: 0,
        };
        for (ids, side) in [(ours, OURS), (theirs, THEIRS)] {
            for id in ids {
                walk.mark(id, side);
            }
        }
        walk
    }

    fn is_over(&self) -> bool {
        self.ours_left + self.theirs_left == 0
    }

    /// The next commit and the sides that have it; its parents are next.
    fn step(&mut self) -> Option<(usize, u8)> {
        let Reverse(row) = self.queue.pop()?;
        let side = self.sides[&row];
        if let Some(left) = self.left(side) {
            *left -= 1;
        }
        let commits = self.commits;
        for parent in &commits[row].parents {
            self.mark(parent, side);
        }
        Some((row, side))
    }

    fn mark(&mut self, id: &CommitId, side: u8) {
        let Some(row) = (self.place)(id) else {
            return;
        };
        let before = self.sides.get(&row).copied().unwrap_or(0);
        let after = before | side;
        if before == after {
            return;
        }
        self.sides.insert(row, after);
        if before == 0 {
            self.queue.push(Reverse(row));
        } else if let Some(left) = self.left(before) {
            *left -= 1;
        }
        if let Some(left) = self.left(after) {
            *left += 1;
        }
    }

    /// The count of the queued commits of one side alone.
    fn left(&mut self, side: u8) -> Option<&mut usize> {
        match side {
            OURS => Some(&mut self.ours_left),
            THEIRS => Some(&mut self.theirs_left),
            _ => None,
        }
    }
}
