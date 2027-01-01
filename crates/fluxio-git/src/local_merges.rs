//! What a pull by rebase does to the merges that were never sent: one takes them apart, the other
//! makes them again, and both lose what was changed by hand in them.

use std::collections::{HashMap, HashSet};

use crate::actions::{Git, PullMode};
use crate::foresee::{Apart, files_in_conflict};
use crate::rehearsal::{ask, told};

/// Merges after this one are not made again to look for changes: each takes git a moment.
const MOST_COMPARED: usize = 100;
/// Lines of a diff after this one are not shown.
const MOST_LINES: usize = 300;

/// What the user knows that a rebase will lose, and agrees to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    /// The merges go: their commits end up in a line.
    pub flat: bool,
    /// The changes made by hand in a merge go.
    pub edits: bool,
}

/// What a rebase would lose, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtStake {
    /// Merges that would be taken apart.
    pub merges: Vec<LocalMerge>,
    pub edits: Vec<MergeEdits>,
}

/// A merge that the followed branch does not have. Those of that branch itself do not count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalMerge {
    pub title: String,
    /// Commits it brought, other merges left out.
    pub brought: usize,
    /// Commits of the current branch beside them.
    pub beside: usize,
}

/// What a merge has that git would not put in it again, and would not ask about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeEdits {
    pub title: String,
    pub files: Vec<String>,
    /// From what git would make to what the merge has.
    pub diff: Vec<String>,
}

/// A commit that the followed branch does not have.
struct Local {
    id: String,
    parents: Vec<String>,
    title: String,
}

impl AtStake {
    pub(crate) fn is_empty(&self) -> bool {
        self.merges.is_empty() && self.edits.is_empty()
    }
}

impl Git {
    /// What a rebase of the current branch on `upstream` would lose without the user knowing.
    pub(crate) fn at_stake(&self, upstream: &str, mode: PullMode, accepted: Accepted) -> AtStake {
        let locals = self.locals(upstream);
        let edits = match accepted.edits {
            true => Vec::new(),
            false => self.merge_edits(&locals),
        };
        let merges = match mode == PullMode::Rebase && !accepted.flat {
            true => own_merges(&locals),
            false => Vec::new(),
        };
        AtStake { merges, edits }
    }

    /// Whether the current branch has merges of its own that `upstream` does not have.
    pub(crate) fn has_own_merges(&self, upstream: &str) -> bool {
        !own_merges(&self.locals(upstream)).is_empty()
    }

    /// The newest first, each before its parents.
    fn locals(&self, upstream: &str) -> Vec<Local> {
        let range = format!("{upstream}..HEAD");
        let format = "--format=%H%x1f%P%x1f%s";
        let said = self.read(&["log", "--topo-order", "--no-show-signature", format, &range]);
        let said = said.unwrap_or_default();
        let locals = said.lines().filter_map(|line| {
            let mut parts = line.splitn(3, '\u{1f}');
            Some(Local {
                id: parts.next()?.to_owned(),
                parents: parts.next()?.split(' ').map(str::to_owned).collect(),
                title: parts.next()?.to_owned(),
            })
        });
        locals.collect()
    }

    fn merge_edits(&self, locals: &[Local]) -> Vec<MergeEdits> {
        let merges = locals.iter().filter(|local| local.parents.len() == 2);
        let merges: Vec<_> = merges.take(MOST_COMPARED).collect();
        if merges.is_empty() {
            return Vec::new();
        }
        let Some(apart) = Apart::new(self) else {
            return Vec::new();
        };
        let edits = merges
            .iter()
            .filter_map(|merge| self.edits_of(&apart, merge));
        edits.collect()
    }

    /// Makes the merge again, apart, and compares. Git asks again about the files in conflict.
    fn edits_of(&self, apart: &Apart, merge: &Local) -> Option<MergeEdits> {
        let mut command = self.command_in(apart);
        command
            .args(["merge-tree", "--write-tree", "--name-only"])
            .args(["--no-messages", "-z"])
            .args(&merge.parents);
        let made = ask(&mut command).ok()?;
        // Older than its version 2.38, git cannot tell.
        if !matches!(made.status.code(), Some(0 | 1)) || made.stdout.is_empty() {
            return None;
        }
        let asked: HashSet<String> = files_in_conflict(&made.stdout).into_iter().collect();
        let tree = String::from_utf8_lossy(&made.stdout);
        let tree = tree.split(['\0', '\n']).next()?;
        let mut command = self.command_in(apart);
        command
            .args(["diff-tree", "-r", "--no-renames", "--name-only", "-z"])
            .args([tree, &merge.id]);
        let changed = told(&mut command).ok()?;
        let changed = String::from_utf8_lossy(&changed.stdout);
        let changed = changed.split('\0').filter(|file| !file.is_empty());
        let files: Vec<String> = changed
            .filter(|file| !asked.contains(*file))
            .map(str::to_owned)
            .collect();
        if files.is_empty() {
            return None;
        }
        let mut command = self.command_in(apart);
        command
            .args(["--literal-pathspecs", "diff-tree", "-r", "-p"])
            .args(["--no-renames", "--no-color", "--no-ext-diff"])
            .args([tree, &merge.id, "--"])
            .args(&files);
        let diff = told(&mut command).map(|said| said.stdout);
        let diff = String::from_utf8_lossy(&diff.unwrap_or_default()).into_owned();
        Some(MergeEdits {
            title: merge.title.clone(),
            files,
            diff: diff.lines().take(MOST_LINES).map(str::to_owned).collect(),
        })
    }
}

/// The merges of something else than the followed branch.
fn own_merges(locals: &[Local]) -> Vec<LocalMerge> {
    let known: HashMap<&str, &Local> = locals.iter().map(|l| (l.id.as_str(), l)).collect();
    let is_own = |local: &&Local| {
        let mut others = local.parents.iter().skip(1);
        others.any(|parent| known.contains_key(parent.as_str()))
    };
    let plain = |reached: &HashSet<&str>| {
        let merges = |id: &&&str| known[**id].parents.len() > 1;
        reached.len() - reached.iter().filter(merges).count()
    };
    let own = locals.iter().filter(is_own).map(|local| {
        let side = reached(&known, &local.parents[..1]);
        let all = reached(&known, &local.parents);
        let brought = plain(&all.difference(&side).copied().collect());
        LocalMerge {
            title: local.title.clone(),
            brought,
            beside: plain(&known.keys().copied().collect()) - brought,
        }
    });
    own.collect()
}

fn reached<'a>(known: &HashMap<&'a str, &'a Local>, from: &'a [String]) -> HashSet<&'a str> {
    let mut stack: Vec<&str> = from.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if let Some(local) = known.get(id)
            && seen.insert(local.id.as_str())
        {
            stack.extend(local.parents.iter().map(String::as_str));
        }
    }
    seen
}
