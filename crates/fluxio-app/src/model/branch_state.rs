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
const BOTH: u8 = OURS | THEIRS;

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
        let mut walk = Walk::default();
        for (id, side) in [(ours, OURS)]
            .into_iter()
            .chain(theirs.iter().map(|id| (*id, THEIRS)))
        {
            self.index
                .get(id)
                .into_iter()
                .for_each(|row| walk.mark(*row, side));
        }
        let (mut ahead, mut behind) = (0, 0);
        while walk.one_sided > 0
            && let Some(Reverse(row)) = walk.queue.pop()
        {
            let side = walk.sides[&row];
            match side {
                OURS => ahead += 1,
                THEIRS => behind += 1,
                _ => {}
            }
            walk.one_sided -= usize::from(side != BOTH);
            for parent in &self.commits[row].parents {
                if let Some(parent) = self.index.get(parent) {
                    walk.mark(*parent, side);
                }
            }
        }
        (ahead, behind)
    }
}

#[derive(Default)]
struct Walk {
    sides: HashMap<usize, u8>,
    queue: BinaryHeap<Reverse<usize>>,
    /// Queued commits that only one side has, as far as is known.
    one_sided: usize,
}

impl Walk {
    fn mark(&mut self, row: usize, side: u8) {
        let before = self.sides.get(&row).copied().unwrap_or(0);
        let after = before | side;
        self.sides.insert(row, after);
        if before == 0 {
            self.queue.push(Reverse(row));
            self.one_sided += usize::from(after != BOTH);
        } else if before != BOTH && after == BOTH {
            self.one_sided -= 1;
        }
    }
}
