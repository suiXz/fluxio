//! Several commits picked or reverted at once: where git is in them, and what would lose one.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, OperationKind, Series, Stop};

use crate::actions::{Git, GitAction, GitFailure, GitProblem};
use crate::finish_flow;

/// Commits looked at to count the ones already made.
const MAX_DONE: usize = 10_000;

/// What git notes in its folder during a series.
pub(crate) struct Sequence {
    pub kind: OperationKind,
    /// The commit git stopped on, then the ones after it.
    todo: Vec<CommitId>,
    /// Where the branch was before the series, and where git left it.
    start: Option<gix::ObjectId>,
    left_at: Option<gix::ObjectId>,
}

impl Sequence {
    pub fn read(repo: &gix::Repository) -> Option<Sequence> {
        let dir = repo.git_dir().join("sequencer");
        let (kind, todo) = parse_todo(&std::fs::read_to_string(dir.join("todo")).ok()?)?;
        // Git writes short ids there.
        let full = |id: String| CommitId::new(full_id(repo, &id).unwrap_or(id));
        Some(Sequence {
            kind,
            todo: todo.into_iter().map(full).collect(),
            start: id_in(&dir.join("head")),
            left_at: id_in(&dir.join("abort-safety")),
        })
    }

    pub fn series(&self, repo: &gix::Repository) -> Series {
        Series {
            done: self.done(repo).unwrap_or(0),
            left: self.todo.len().saturating_sub(1),
        }
    }

    /// Commits made since the start, by first parent.
    fn done(&self, repo: &gix::Repository) -> Option<usize> {
        let start = self.start?;
        let mut id = repo.head_id().ok()?.detach();
        for done in 0..MAX_DONE {
            if id == start {
                return Some(done);
            }
            id = repo.find_commit(id).ok()?.parent_ids().next()?.detach();
        }
        None
    }

    /// Why git waits when no commit is being applied. A branch that moved since git left it got
    /// the commit from the user; otherwise something kept git from applying it.
    pub fn stop(&self, repo: &gix::Repository) -> Option<Stop> {
        let head = repo.head_id().ok().map(gix::Id::detach);
        match head == self.left_at {
            true => Some(Stop::Blocked(self.todo.first()?.clone())),
            false => Some(Stop::Between),
        }
    }
}

/// The object a short id stands for, unless there are several.
fn full_id(repo: &gix::Repository, short: &str) -> Option<String> {
    let prefix = gix::hash::Prefix::from_hex(short).ok()?;
    let found = repo.objects.lookup_prefix(prefix, None).ok()??.ok()?;
    Some(found.to_string())
}

fn id_in(path: &Path) -> Option<gix::ObjectId> {
    let text = std::fs::read_to_string(path).ok()?;
    gix::ObjectId::from_hex(text.trim().as_bytes()).ok()
}

/// The ids of a todo file, and what is done with them.
fn parse_todo(text: &str) -> Option<(OperationKind, Vec<String>)> {
    let mut lines = text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let kind = match words.next()? {
            "pick" | "p" => OperationKind::CherryPick,
            "revert" => OperationKind::Revert,
            _ => return None,
        };
        Some((kind, words.next()?.to_owned()))
    });
    let (kind, first) = lines.next()?;
    let ids = std::iter::once(first).chain(lines.map(|(_, id)| id));
    Some((kind, ids.collect()))
}

impl Git {
    /// Starts a series, or goes on with one, without ever leaving a commit behind.
    pub(crate) fn check_series(&self, action: &GitAction) -> Result<(), GitFailure> {
        let (commits, starting) = match action {
            GitAction::CherryPick {
                commits,
                mainline: None,
            }
            | GitAction::Revert {
                commits,
                mainline: None,
            } if commits.len() > 1 => {
                let commits = commits.iter().map(CommitId::to_string).collect();
                (commits, true)
            }
            GitAction::Continue(OperationKind::CherryPick | OperationKind::Revert)
            | GitAction::SkipCommit(OperationKind::CherryPick | OperationKind::Revert)
            | GitAction::KeepEmpty => (self.commits_after(), false),
            _ => return Ok(()),
        };
        if starting && self.has_merge(&commits) {
            return Err(GitProblem::MergeInSeries.into());
        }
        if matches!(action, GitAction::Continue(_)) && self.is_blocked() {
            return Err(GitProblem::SeriesBlocked.into());
        }
        if commits.is_empty() {
            return Ok(());
        }
        let changed = self.changed_files(starting)?;
        if changed.is_empty() {
            return Ok(());
        }
        let touched = self.touched(&commits)?;
        let mut files: Vec<String> = changed.intersection(&touched).cloned().collect();
        files.sort_unstable();
        match files.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::ChangedFilesInSeries(files).into()),
        }
    }

    /// Whether commits are left to apply.
    pub(crate) fn in_series(&self) -> bool {
        self.todo().is_some()
    }

    /// Whether git waits before a commit it could not apply: going on would pass over it.
    pub(crate) fn is_blocked(&self) -> bool {
        let applying = ["CHERRY_PICK_HEAD", "REVERT_HEAD"].iter().any(|name| {
            self.git_path(name)
                .is_some_and(|path| path.symlink_metadata().is_ok())
        });
        let left_at = self
            .git_path("sequencer/abort-safety")
            .and_then(|path| std::fs::read_to_string(path).ok());
        let head = self.read(&["rev-parse", "HEAD"]);
        let stays = left_at.is_some_and(|id| Some(id.trim()) == head.as_deref());
        !applying && stays && self.in_series()
    }

    fn todo(&self) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.git_path("sequencer/todo")?).ok()?;
        Some(parse_todo(&text)?.1)
    }

    /// What git has begun and not ended.
    pub(crate) fn under_way(&self) -> Option<OperationKind> {
        let folder = PathBuf::from(self.read(&["rev-parse", "--absolute-git-dir"])?);
        let kind = self.started_by_git(&folder);
        let is_ours = matches!(
            kind,
            None | Some(OperationKind::Merge | OperationKind::Squash)
        );
        match is_ours && finish_flow::is_waiting(&folder) {
            true => Some(OperationKind::Flow),
            false => kind,
        }
    }

    /// The same without the end of a branch of GitFlow, which git knows nothing of.
    pub(crate) fn started_by_git(&self, folder: &Path) -> Option<OperationKind> {
        [
            ("rebase-merge", OperationKind::Rebase),
            ("rebase-apply/applying", OperationKind::Patch),
            ("rebase-apply", OperationKind::Rebase),
            ("CHERRY_PICK_HEAD", OperationKind::CherryPick),
            ("REVERT_HEAD", OperationKind::Revert),
            ("MERGE_HEAD", OperationKind::Merge),
        ]
        .into_iter()
        .find(|(name, _)| folder.join(name).symlink_metadata().is_ok())
        .map(|(_, kind)| kind)
        .or_else(|| self.is_squashing(folder).then_some(OperationKind::Squash))
    }

    fn git_path(&self, name: &str) -> Option<PathBuf> {
        let path = self.read(&["rev-parse", "--git-path", name])?;
        Some(self.root.join(path))
    }

    /// Full ids of the commits after the one git stopped on.
    fn commits_after(&self) -> Vec<String> {
        let todo = self.todo().unwrap_or_default();
        if todo.len() < 2 {
            return Vec::new();
        }
        let mut args = vec!["rev-parse"];
        args.extend(todo[1..].iter().map(String::as_str));
        let ids = self.read(&args).unwrap_or_default();
        ids.lines().map(str::to_owned).collect()
    }

    fn has_merge(&self, commits: &[String]) -> bool {
        let mut args = vec!["rev-list", "--no-walk", "--min-parents=2"];
        args.extend(commits.iter().map(String::as_str));
        self.read(&args).is_some_and(|merges| !merges.is_empty())
    }

    /// Changed and new files; the staged ones only count when a series starts. The files in
    /// conflict belong to the commit being applied.
    pub(crate) fn changed_files(&self, staged: bool) -> Result<HashSet<String>, GitFailure> {
        let args = [
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ];
        let said = self.output(&args, None)?;
        let files = said.split('\0').filter_map(|entry| {
            let (marks, file) = entry.split_at_checked(3)?;
            let conflict = marks.contains('U') || marks == "AA " || marks == "DD ";
            let changed = staged || !marks[1..].starts_with(' ');
            (changed && !conflict).then(|| file.to_owned())
        });
        Ok(files.collect())
    }

    /// Files the commits change.
    fn touched(&self, commits: &[String]) -> Result<HashSet<String>, GitFailure> {
        let args = [
            "diff-tree",
            "--stdin",
            "-r",
            "--root",
            "--no-commit-id",
            "--name-only",
            "--no-renames",
            "-z",
        ];
        let mut ids = commits.join("\n");
        ids.push('\n');
        let said = self.output(&args, Some(ids.into_bytes()))?;
        let files = said.split('\0').filter(|file| !file.is_empty());
        Ok(files.map(str::to_owned).collect())
    }

    /// Normal output of a command that changes nothing, as it is.
    pub(crate) fn output(
        &self,
        args: &[&str],
        input: Option<Vec<u8>>,
    ) -> Result<String, GitFailure> {
        let mut command = self.command();
        let never = AtomicBool::new(false);
        let [_, said] = self.launch_output(command.args(args), input, &never, true)?;
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_todo_file_gives_its_commits_and_what_is_done_with_them() {
        let picks = parse_todo("pick 1a2b3c4 One\n\n# note\npick 5d6e7f8 Two\n").unwrap();
        assert_eq!(picks.0, OperationKind::CherryPick);
        assert_eq!(picks.1, ["1a2b3c4", "5d6e7f8"]);
        let reverts = parse_todo("revert 1a2b3c4 One\n").unwrap();
        assert_eq!(reverts.0, OperationKind::Revert);
        assert!(parse_todo("").is_none());
        assert!(parse_todo("pick\n").is_none());
    }
}
