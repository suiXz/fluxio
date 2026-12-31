//! How far local branches are from the remote ones they follow.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use fluxio_core::{CommitId, GitRef, Head, History, RefKind, Tracking};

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

/// State of each local branch, by name.
pub fn branch_states(
    tracking: Vec<Tracking>,
    refs: &[GitRef],
    head: &Head,
    history: &History,
) -> HashMap<String, BranchState> {
    let row = |id: &CommitId| history.row_of(id);
    let targets: HashMap<&str, usize> = refs
        .iter()
        .filter_map(|r| Some((r.full_name.as_str(), row(&r.target)?)))
        .collect();
    let names: HashSet<&str> = refs.iter().map(|r| r.full_name.as_str()).collect();
    let remotes = refs.iter();
    let remotes = remotes.filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
    let remotes: Vec<usize> = remotes.filter_map(|r| row(&r.target)).collect();
    let state = |tracking: Tracking| {
        let local = targets.get(format!("refs/heads/{}", tracking.branch).as_str());
        let upstream = tracking.upstream.as_ref();
        let on_remote = upstream.is_some_and(|u| names.contains(u.full_name.as_str()));
        let upstream = upstream.and_then(|u| targets.get(u.full_name.as_str()));
        let is_head = matches!(head, Head::Branch { name, .. } if *name == tracking.branch);
        let count = |theirs: &[usize]| {
            let counted = local.and_then(|local| count_apart(history, *local, theirs));
            // Not known until the rest of the history is read.
            counted.unwrap_or_default()
        };
        let (ahead, behind) = match upstream {
            Some(upstream) => count(&[*upstream]),
            None if is_head && !on_remote => (count(&remotes).0, 0),
            None => (0, 0),
        };
        BranchState {
            on_remote,
            tracking,
            ahead,
            behind,
        }
    };
    let states = tracking.into_iter().map(state);
    states.map(|s| (s.tracking.branch.clone(), s)).collect()
}

/// Commits only `ours` has, then commits only `theirs` have, given by row; stops at the ones they
/// share.
pub fn divergence(history: &History, ours: usize, theirs: &[usize]) -> (usize, usize) {
    count_apart(history, ours, theirs).unwrap_or_default()
}

/// The same; nothing when it takes commits that are still to be read.
fn count_apart(history: &History, ours: usize, theirs: &[usize]) -> Option<(usize, usize)> {
    let mut walk = Walk::new(history, &[ours], theirs);
    let (mut ahead, mut behind) = (0, 0);
    while !walk.is_over() {
        let step = walk.step();
        let is_last =
            |(row, _): (usize, u8)| history.parent_rows(row).count() < history.parents(row).len();
        if history.is_partial() && step.is_some_and(is_last) {
            return None;
        }
        match step {
            Some((_, OURS)) => ahead += 1,
            Some((_, THEIRS)) => behind += 1,
            _ => {}
        }
    }
    Some((ahead, behind))
}

/// Rows of the commits that `ours` have and `theirs` do not, in order; only the ones above the
/// commits they share are read.
pub fn own_rows(history: &History, ours: &[usize], theirs: &[usize]) -> Vec<usize> {
    let mut walk = Walk::new(history, ours, theirs);
    let mut own = Vec::new();
    while walk.ours_left > 0 {
        own.extend(walk.step().filter(|(_, side)| *side == OURS).map(|s| s.0));
    }
    own
}

/// Goes down two histories at once, children before their parents.
struct Walk<'a> {
    history: &'a History,
    sides: HashMap<usize, u8>,
    queue: BinaryHeap<Reverse<usize>>,
    /// Queued commits that only one side has, as far as is known.
    ours_left: usize,
    theirs_left: usize,
}

impl<'a> Walk<'a> {
    fn new(history: &'a History, ours: &[usize], theirs: &[usize]) -> Self {
        let mut walk = Self {
            history,
            sides: HashMap::new(),
            queue: BinaryHeap::new(),
            ours_left: 0,
            theirs_left: 0,
        };
        for (rows, side) in [(ours, OURS), (theirs, THEIRS)] {
            for row in rows {
                walk.mark(*row, side);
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
        let history = self.history;
        for parent in history.parent_rows(row) {
            self.mark(parent, side);
        }
        Some((row, side))
    }

    fn mark(&mut self, row: usize, side: u8) {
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
