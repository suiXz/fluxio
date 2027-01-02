//! The graph reduced to the current branch and the one it comes from: which commits stay, and
//! which ones are folded into the merge that brought them.

use std::collections::{BTreeMap, HashMap};

use fluxio_core::{GitFlow, GitRef, Head, History, RefKind, Remote};

use super::branch_state::{BranchState, own_rows};

/// What the user asked for in a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Focus {
    /// The commits of the branches merged in the base are shown too.
    pub merged: bool,
    /// The base chosen for a branch, by their full names, in place of the one Fluxio finds.
    pub bases: BTreeMap<String, String>,
}

/// What is kept of the reduced graph for a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GraphFocus {
    pub on: bool,
    #[serde(flatten)]
    pub asked: Focus,
}

impl GraphFocus {
    /// What the graph is to be reduced to now.
    pub fn wanted(&self) -> Option<Focus> {
        self.on.then(|| self.asked.clone())
    }
}

/// What the graph is reduced to.
#[derive(Clone, Debug)]
pub struct Focused {
    /// None when HEAD is on no branch.
    pub branch: Option<GitRef>,
    /// None on a main branch, or without any to compare with.
    pub base: Option<GitRef>,
    /// The one that Fluxio finds.
    pub found: Option<GitRef>,
    /// Commits of the branch that the base does not have.
    pub since: usize,
    /// How many commits each merge hides, by row.
    pub(super) folded: HashMap<usize, usize>,
}

/// What is known of the repository besides its history.
pub(super) struct Known<'a> {
    pub head: &'a Head,
    pub refs: &'a [GitRef],
    pub branches: &'a HashMap<String, BranchState>,
    pub remotes: &'a [Remote],
    pub flow: Option<&'a GitFlow>,
}

impl<'a> Known<'a> {
    fn named(&self, full_name: &str) -> Option<&'a GitRef> {
        self.refs.iter().find(|r| r.full_name == full_name)
    }

    /// The branches that others start from, the likeliest first.
    fn mains(&self) -> Vec<&'a GitRef> {
        let flow = self.flow.map(|flow| flow.develop.as_str());
        let remotes = self.remotes.iter();
        let remotes = remotes.filter_map(|remote| remote.default_branch.as_deref());
        let names = flow.into_iter().chain(remotes).chain(["main", "master"]);
        let mut mains: Vec<&GitRef> = Vec::new();
        for name in names {
            let local = self.named(&format!("refs/heads/{name}"));
            // Without a local one, the first of the remotes.
            let found = local.or_else(|| {
                let mut remotes = self.remotes.iter();
                remotes.find_map(|r| self.named(&format!("refs/remotes/{}/{name}", r.name)))
            });
            if let Some(found) = found.filter(|found| !mains.contains(found)) {
                mains.push(found);
            }
        }
        mains
    }

    /// The branch, then the remote one it follows, by row.
    fn tips(&self, history: &History, branch: &GitRef) -> Vec<usize> {
        let state = self.branches.get(&branch.name);
        let state = state.filter(|_| branch.kind == RefKind::LocalBranch);
        let upstream = state.and_then(|state| state.tracking.upstream.as_ref());
        let upstream = upstream.and_then(|upstream| self.named(&upstream.full_name));
        let tips = [Some(branch), upstream].into_iter().flatten();
        tips.filter_map(|r| history.row_of(&r.target)).collect()
    }
}

/// The commits that stay, and what is said of them; none without any commit.
pub(super) fn reduce(
    history: &History,
    known: &Known,
    focus: &Focus,
) -> Option<(Vec<bool>, Focused)> {
    let head = history.row_of(known.head.target()?)?;
    let branch = match known.head {
        Head::Branch { name, .. } => known.named(&format!("refs/heads/{name}")),
        _ => None,
    };
    let mut tips = branch.map_or_else(Vec::new, |branch| known.tips(history, branch));
    if !tips.contains(&head) {
        tips.push(head);
    }
    let mains = known.mains();
    let is_main = branch.is_some_and(|branch| mains.contains(&branch));
    // The closest one: the branch has the fewest commits that it does not have.
    let since = |base: &GitRef| own_rows(history, &[head], &known.tips(history, base)).len();
    let found = match is_main {
        true => None,
        false => mains.iter().min_by_key(|base| since(base)).copied(),
    };
    let chosen = branch.and_then(|branch| focus.bases.get(&branch.full_name));
    let chosen = chosen.and_then(|name| known.named(name));
    let base = chosen.filter(|base| Some(*base) != branch).or(found);

    // The base, or the main branch itself, is followed by its first parents.
    let (own, line) = match base {
        Some(base) => {
            let line = known.tips(history, base);
            (own_rows(history, &tips, &line), line)
        }
        None if is_main => (Vec::new(), tips),
        None => (own_rows(history, &tips, &[]), Vec::new()),
    };
    let mut keep = vec![false; history.len()];
    for row in &own {
        keep[*row] = true;
    }
    let starts = own.iter().flat_map(|row| history.parent_rows(*row));
    // Where the branch starts from may have been merged in the base: it stays tied to it.
    let starts: Vec<usize> = starts.filter(|row| !keep[*row]).collect();
    if focus.merged {
        let all = history.reached(line.into_iter().chain(starts));
        keep.iter_mut()
            .zip(all)
            .for_each(|(kept, all)| *kept |= all);
    } else {
        for start in line.into_iter().chain(starts) {
            let mut next = Some(start);
            while let Some(row) = next.filter(|row| !keep[*row]) {
                keep[row] = true;
                next = history.first_parent(row);
            }
        }
    }
    // A stash goes with the commit it was made on.
    let stashes = known.refs.iter().filter(|r| r.kind == RefKind::Stash);
    for stash in stashes.filter_map(|r| history.row_of(&r.target)) {
        keep[stash] |= history.first_parent(stash).is_some_and(|row| keep[row]);
    }
    let focused = Focused {
        branch: branch.cloned(),
        base: base.cloned(),
        found: found.cloned(),
        since: base.map_or(0, since),
        folded: folded(history, &keep),
    };
    Some((keep, focused))
}

/// How many commits are left out at each merge that stays, by its row among those that do: each
/// one counts in the first merge that brought it.
fn folded(history: &History, keep: &[bool]) -> HashMap<usize, usize> {
    let mut counts = HashMap::new();
    let mut seen = keep.to_vec();
    let mut row = keep.iter().filter(|kept| **kept).count();
    for place in (0..history.len()).rev().filter(|place| keep[*place]) {
        row -= 1;
        let mut stack: Vec<usize> = history.parent_rows(place).skip(1).collect();
        let mut count = 0;
        while let Some(merged) = stack.pop() {
            if !std::mem::replace(&mut seen[merged], true) {
                count += 1;
                stack.extend(history.parent_rows(merged));
            }
        }
        if count > 0 {
            counts.insert(row, count);
        }
    }
    counts
}
