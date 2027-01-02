//! What several commits change together, without the ones left out between them. No file and no
//! branch is touched: git only keeps a few objects without a name, which it cleans up later.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::CommitId;

use crate::actions::Git;
use crate::rehearsal::{Untold, commit_of, put_after, told};

/// More commits than this are not put together when some are left out: each takes git a moment.
pub const MOST_TOGETHER: usize = 200;

/// Commits named in one command.
const AT_ONCE: usize = 500;

/// Two commits whose difference is what the chosen ones change together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cumulative {
    pub base: CommitId,
    pub target: CommitId,
    pub left_out: LeftOut,
    /// The files that cannot be told without a commit left out.
    pub mixed: Vec<String>,
    /// The commit that the first of these files needs.
    pub missing: Option<CommitId>,
}

/// The commits around the chosen ones that are not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// So many between them; none when they follow each other.
    Between(usize),
    /// The chosen ones are on several branches.
    Elsewhere,
}

/// Why nothing can be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCumulative {
    /// More than `MOST_TOGETHER`, with others between them.
    TooMany,
    Untold(Untold),
}

impl From<Untold> for NoCumulative {
    fn from(untold: Untold) -> Self {
        Self::Untold(untold)
    }
}

impl Git {
    /// What `commits`, the oldest first, change together.
    pub fn cumulative(
        &self,
        commits: &[CommitId],
        cancelled: &AtomicBool,
    ) -> Result<Cumulative, NoCumulative> {
        let (Some(oldest), Some(newest)) = (commits.first(), commits.last()) else {
            return Err(Untold::Unreadable.into());
        };
        let parents = self.first_parents(commits, cancelled)?;
        let parent_of = |commit: &CommitId| parents.get(commit).cloned().flatten();
        let mut start = newest;
        while let Some((parent, _)) = parent_of(start).and_then(|up| parents.get_key_value(&up)) {
            start = parent;
        }
        // All of them, when the others came with a merge.
        let whole = self.since(parent_of(start).as_ref(), newest)?;
        if commits.iter().all(|commit| whole.contains(commit)) {
            return Ok(Cumulative {
                base: self.parent_or_nothing(parent_of(start))?,
                target: newest.clone(),
                left_out: LeftOut::Between(0),
                mixed: Vec::new(),
                missing: None,
            });
        }
        if commits.len() > MOST_TOGETHER {
            return Err(NoCumulative::TooMany);
        }
        let around = self.since(parent_of(oldest).as_ref(), newest)?;
        let left_out = match commits.iter().all(|commit| around.contains(commit)) {
            true => LeftOut::Between(around.len() - commits.len()),
            false => LeftOut::Elsewhere,
        };
        let base = self.parent_or_nothing(parent_of(oldest))?;
        let mut told = Cumulative {
            target: base.clone(),
            base,
            left_out,
            mixed: Vec::new(),
            missing: None,
        };
        let chosen: HashSet<&CommitId> = commits.iter().collect();
        for commit in commits {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Untold::Cancelled.into());
            }
            let parent = self.parent_or_nothing(parent_of(commit))?;
            if parent == told.target {
                told.target = commit.clone();
                continue;
            }
            let (tree, mixed) = put_after(self.command(), &told.target, &parent, commit)?;
            if !mixed.is_empty() && told.missing.is_none() {
                told.missing = self.needed(&told.base, &parent, &mixed, &chosen);
            }
            told.mixed.extend(mixed);
            told.target = commit_of(self.command(), &tree, Some(&told.target))?;
        }
        told.mixed.sort_unstable();
        told.mixed.dedup();
        Ok(told)
    }

    /// The commit each one came after; none for the first of a repository.
    fn first_parents(
        &self,
        commits: &[CommitId],
        cancelled: &AtomicBool,
    ) -> Result<HashMap<CommitId, Option<CommitId>>, Untold> {
        let mut known = HashMap::new();
        // A command line has a limit.
        for some in commits.chunks(AT_ONCE) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Untold::Cancelled);
            }
            let mut command = self.command();
            command
                .args(["rev-list", "--no-walk=unsorted", "--parents"])
                .args(some.iter().map(CommitId::as_str));
            let said = told(&mut command)?;
            known.extend(
                String::from_utf8_lossy(&said.stdout)
                    .lines()
                    .filter_map(|line| {
                        let mut ids = line.split(' ').map(CommitId::new);
                        Some((ids.next()?, ids.next()))
                    }),
            );
        }
        let complete = commits.iter().all(|commit| known.contains_key(commit));
        complete.then_some(known).ok_or(Untold::Unreadable)
    }

    /// The commits up to `newest`, without `base` and the ones before it.
    fn since(
        &self,
        base: Option<&CommitId>,
        newest: &CommitId,
    ) -> Result<HashSet<CommitId>, Untold> {
        let mut command = self.command();
        command.args(["rev-list", newest.as_str()]);
        if let Some(base) = base {
            command.arg(format!("^{base}"));
        }
        let said = told(&mut command)?;
        let said = String::from_utf8_lossy(&said.stdout);
        Ok(said.lines().map(CommitId::new).collect())
    }

    /// The parent, or an empty commit before the first one.
    fn parent_or_nothing(&self, parent: Option<CommitId>) -> Result<CommitId, Untold> {
        if let Some(parent) = parent {
            return Ok(parent);
        }
        // Its input is empty: this is the tree without any file.
        let mut command = self.command();
        command.args(["hash-object", "-t", "tree", "-w", "--stdin"]);
        let said = told(&mut command)?;
        let tree = String::from_utf8_lossy(&said.stdout);
        commit_of(self.command(), tree.trim(), None)
    }

    /// The last commit left out, up to `until`, that changed one of these files.
    fn needed(
        &self,
        base: &CommitId,
        until: &CommitId,
        files: &[String],
        chosen: &HashSet<&CommitId>,
    ) -> Option<CommitId> {
        let mut command = self.command();
        command
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["rev-list", "--no-merges", until.as_str()])
            .args([&format!("^{base}"), "--"])
            .args(files);
        let said = told(&mut command).ok()?;
        let said = String::from_utf8_lossy(&said.stdout);
        let mut found = said.lines().map(CommitId::new);
        found.find(|commit| !chosen.contains(commit))
    }
}
