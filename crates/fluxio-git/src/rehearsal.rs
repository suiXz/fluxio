//! A rebase tried out commit by commit, without touching the files, the branches or the
//! repository: says where it would stop, and on which files.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::CommitId;

use crate::actions::Git;
use crate::foresee::{Apart, files_in_conflict};

/// Commits after this one are not tried: each takes git a moment.
pub const MOST_TRIED: usize = 200;

/// Git says so when it does not know an option.
const USAGE: i32 = 129;

/// What a rebase would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forecast {
    /// Commits to replay.
    pub total: usize,
    /// How many were looked at: all of them, but in a very long rebase.
    pub checked: usize,
    pub stop: Option<Stop>,
}

/// Where a rebase would stop, the first commit to replay being 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub at: usize,
    pub files: Vec<String>,
    /// The commits after it that change the same files: what becomes of them depends on how the
    /// conflict is resolved.
    pub doubtful: Vec<usize>,
}

/// Why nothing can be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untold {
    /// Before its version 2.40, git cannot try a commit out.
    OldGit,
    /// Something is missing, as in a partial clone.
    Unreadable,
    Cancelled,
}

/// The commits already tried, which the next try starts from.
pub struct Rehearsal {
    apart: Apart,
    onto: CommitId,
    /// Each commit with what it became.
    done: Vec<(CommitId, CommitId)>,
}

enum Replayed {
    Clean(CommitId),
    Conflict(Vec<String>),
}

impl Git {
    /// What replaying `commits`, the oldest first, on `onto` would do. `last` keeps what was tried,
    /// for the next time.
    pub fn rehearse(
        &self,
        last: &mut Option<Rehearsal>,
        onto: &CommitId,
        commits: &[CommitId],
        cancelled: &AtomicBool,
    ) -> Result<Forecast, Untold> {
        let tried = &commits[..commits.len().min(MOST_TRIED)];
        let mut forecast = Forecast {
            total: commits.len(),
            checked: tried.len(),
            stop: None,
        };
        if tried.is_empty() {
            return Ok(forecast);
        }
        if last.as_ref().is_none_or(|last| last.onto != *onto) {
            *last = Some(Rehearsal {
                apart: Apart::new(self).ok_or(Untold::Unreadable)?,
                onto: onto.clone(),
                done: Vec::new(),
            });
        }
        let Some(rehearsal) = last else {
            return Err(Untold::Unreadable);
        };
        let parents = self.parents_of(&rehearsal.apart, tried)?;
        let same = rehearsal.done.iter().zip(tried);
        let kept = same.take_while(|((done, _), next)| done == *next).count();
        rehearsal.done.truncate(kept);
        for (at, commit) in tried.iter().enumerate().skip(kept) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Untold::Cancelled);
            }
            let current = rehearsal.done.last().map_or(onto, |(_, made)| made).clone();
            let parent = parents.get(commit).ok_or(Untold::Unreadable)?;
            let replayed = match *parent == current {
                // Already in its place, as for git.
                true => Replayed::Clean(commit.clone()),
                false => self.replay(&rehearsal.apart, &current, parent, commit)?,
            };
            match replayed {
                Replayed::Clean(made) => rehearsal.done.push((commit.clone(), made)),
                Replayed::Conflict(files) => {
                    let doubtful = self.changing(&rehearsal.apart, &commits[at + 1..], &files);
                    let doubtful = doubtful.into_iter().map(|after| at + 1 + after).collect();
                    forecast.stop = Some(Stop {
                        at,
                        files,
                        doubtful,
                    });
                    break;
                }
            }
        }
        Ok(forecast)
    }

    /// What `git rebase` would do of the branch at `from`, put on `onto`.
    pub fn foresee_rebase(
        &self,
        onto: &CommitId,
        from: &CommitId,
        cancelled: &AtomicBool,
    ) -> Result<Forecast, Untold> {
        // The commits git takes: not the ones that `onto` already has under another id.
        let mut command = self.command();
        command
            .args(["rev-list", "--reverse", "--topo-order", "--no-merges"])
            .args(["--right-only", "--cherry-pick"])
            .arg(format!("{onto}...{from}"));
        let said = told(&mut command)?;
        let commits = String::from_utf8_lossy(&said.stdout);
        let commits: Vec<CommitId> = commits.lines().map(CommitId::new).collect();
        self.rehearse(&mut None, onto, &commits, cancelled)
    }

    /// `commit`, which came after `parent`, put after `current`.
    fn replay(
        &self,
        apart: &Apart,
        current: &CommitId,
        parent: &CommitId,
        commit: &CommitId,
    ) -> Result<Replayed, Untold> {
        let (tree, files) = put_after(self.command_in(apart), current, parent, commit)?;
        if !files.is_empty() {
            return Ok(Replayed::Conflict(files));
        }
        commit_of(self.command_in(apart), &tree, Some(current)).map(Replayed::Clean)
    }

    fn parents_of(
        &self,
        apart: &Apart,
        commits: &[CommitId],
    ) -> Result<HashMap<CommitId, CommitId>, Untold> {
        let mut command = self.command_in(apart);
        command
            .args(["rev-list", "--no-walk=unsorted", "--parents"])
            .args(commits.iter().map(CommitId::as_str));
        let said = told(&mut command)?;
        let said = String::from_utf8_lossy(&said.stdout);
        let pairs = said.lines().filter_map(|line| {
            let mut ids = line.split(' ');
            Some((CommitId::new(ids.next()?), CommitId::new(ids.next()?)))
        });
        Ok(pairs.collect())
    }

    /// The places of the commits that change one of these files.
    fn changing(&self, apart: &Apart, commits: &[CommitId], files: &[String]) -> Vec<usize> {
        let commits = &commits[..commits.len().min(MOST_TRIED)];
        if commits.is_empty() {
            return Vec::new();
        }
        let mut command = self.command_in(apart);
        command
            .args(["log", "--no-walk=unsorted", "--name-only", "--no-renames"])
            .args(["-z", "--format=%x01%H%x00"])
            .args(commits.iter().map(CommitId::as_str));
        let Ok(said) = told(&mut command) else {
            return Vec::new();
        };
        let said = String::from_utf8_lossy(&said.stdout);
        let files: HashSet<&str> = files.iter().map(String::as_str).collect();
        let touching: HashSet<&str> = said
            .split('\u{1}')
            .filter_map(|commit| commit.split_once('\0'))
            .filter(|(_, names)| {
                let mut names = names.split('\0').map(|name| name.trim_start_matches('\n'));
                names.any(|name| files.contains(name))
            })
            .map(|(id, _)| id)
            .collect();
        let places = commits.iter().enumerate();
        let places = places.filter(|(_, commit)| touching.contains(commit.as_str()));
        places.map(|(place, _)| place).collect()
    }
}

/// The tree of `commit`, which came after `parent`, put after `current`, and its files in conflict.
pub(crate) fn put_after(
    mut git: Command,
    current: &CommitId,
    parent: &CommitId,
    commit: &CommitId,
) -> Result<(String, Vec<String>), Untold> {
    git.args(["merge-tree", "--write-tree", "--name-only"])
        .args(["--no-messages", "-z"])
        .arg(format!("--merge-base={parent}"))
        .args([current.as_str(), commit.as_str()]);
    let output = ask(&mut git)?;
    let files = match output.status.code() {
        Some(0) => Vec::new(),
        // Without the tree it made, git has stopped before the merge.
        Some(1) if !output.stdout.is_empty() => files_in_conflict(&output.stdout),
        Some(USAGE) => return Err(Untold::OldGit),
        _ => return Err(Untold::Unreadable),
    };
    let said = String::from_utf8_lossy(&output.stdout);
    let tree = said.split(['\0', '\n']).next().unwrap_or_default();
    Ok((tree.to_owned(), files))
}

/// A commit without a name for a tree: git wants commits to start from. Who made it does not
/// matter, and the same tree always gives the same commit.
pub(crate) fn commit_of(
    mut git: Command,
    tree: &str,
    parent: Option<&CommitId>,
) -> Result<CommitId, Untold> {
    for who in ["AUTHOR", "COMMITTER"] {
        git.env(format!("GIT_{who}_NAME"), "Fluxio")
            .env(format!("GIT_{who}_EMAIL"), "fluxio@localhost")
            .env(format!("GIT_{who}_DATE"), "@0 +0000");
    }
    git.args(["commit-tree", tree, "-m", "tried out"]);
    if let Some(parent) = parent {
        git.args(["-p", parent.as_str()]);
    }
    let made = told(&mut git)?;
    let made = String::from_utf8_lossy(&made.stdout);
    Ok(CommitId::new(made.trim()))
}

/// Runs a command that may not get anything from a server.
pub(crate) fn ask(command: &mut Command) -> Result<Output, Untold> {
    // Git knows the first since its version 2.45, and the second in all of them.
    command
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none");
    command.output().map_err(|_| Untold::Unreadable)
}

pub(crate) fn told(command: &mut Command) -> Result<Output, Untold> {
    let output = ask(command)?;
    let answered = output.status.success();
    answered.then_some(output).ok_or(Untold::Unreadable)
}
