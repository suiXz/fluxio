//! Takes a few files of a stash, which stays: git applies another stash, made of them alone.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use crate::actions::{Git, GitAction, GitFailure, GitProblem};

/// Who makes the commits that only last for the time of the action.
const NOBODY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Fluxio"),
    ("GIT_AUTHOR_EMAIL", "fluxio@localhost"),
    ("GIT_COMMITTER_NAME", "Fluxio"),
    ("GIT_COMMITTER_EMAIL", "fluxio@localhost"),
];

/// The files of a commit among some names: their mode, their kind and their id, as git says them.
type Entries = BTreeMap<String, String>;

impl Git {
    /// Merges files of a stash with the ones on disk, which must have no uncommitted change.
    pub(crate) fn take_from_stash(
        &self,
        action: &GitAction,
        stash: &CommitId,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let parents = self.read(&["rev-parse", &format!("{stash}^@")]);
        let parents = parents.ok_or(GitProblem::StashGone)?;
        let parents: Vec<&str> = parents.lines().collect();
        let base = *parents.first().ok_or(GitProblem::StashGone)?;
        let kept = self.entries(stash.as_str(), paths, cancelled)?;
        let old = self.entries(base, paths, cancelled)?;
        let new = match parents.get(2) {
            Some(new) => self.entries(new, paths, cancelled)?,
            None => Entries::new(),
        };
        let absent = |path: &&String| {
            let found = [&kept, &old, &new];
            !found.iter().any(|entries| entries.contains_key(*path))
        };
        let absent: Vec<String> = paths.iter().filter(absent).cloned().collect();
        if !absent.is_empty() {
            return Err(GitProblem::NotInCommit(absent).into());
        }
        self.check_free(&new, paths, cancelled)?;

        // A file of the stash, or its deletion, over the commit the stash was made on.
        let followed = paths.iter().filter(|path| !new.contains_key(*path));
        let lines = followed.map(|path| match kept.get(path) {
            Some(entry) => format!("{entry}\t{path}"),
            None => format!("0 {}\t{path}", "0".repeat(base.len())),
        });
        let tree = self.tree_with(Some(base), lines.collect(), cancelled)?;
        let index = self.passing_commit(&format!("{base}^{{tree}}"), &[base], cancelled)?;
        let mut parents = vec![base.to_owned(), index];
        if !new.is_empty() {
            let lines = new.iter().map(|(path, entry)| format!("{entry}\t{path}"));
            let tree = self.tree_with(None, lines.collect(), cancelled)?;
            parents.push(self.passing_commit(&tree, &[], cancelled)?);
        }
        let parents: Vec<&str> = parents.iter().map(String::as_str).collect();
        let part = self.passing_commit(&tree, &parents, cancelled)?;

        let conflicts_before = !self.conflicts().is_empty();
        let mut command = self.command();
        command.args(["stash", "apply", &part]);
        self.launch(&mut command, None, cancelled)
            .map_err(|failure| self.with_what_is_left(action, failure, conflicts_before))
    }

    /// Refuses files that git would refuse, and says which.
    fn check_free(
        &self,
        new: &Entries,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let is_there = |path: &&String| self.root.join(path).symlink_metadata().is_ok();
        let there: Vec<String> = new.keys().filter(is_there).cloned().collect();
        if !there.is_empty() {
            return Err(GitProblem::AlreadyThere(there).into());
        }
        let blocked = |path: &&String| self.file_above(path).is_some();
        let blocked: Vec<String> = paths.iter().filter(blocked).cloned().collect();
        if !blocked.is_empty() {
            return Err(GitProblem::NameTaken(blocked).into());
        }
        let changed = self.changed_here(paths, cancelled)?;
        match changed.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::ChangedHere(changed).into()),
        }
    }

    fn entries(
        &self,
        commit: &str,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<Entries, GitFailure> {
        let found = self.among(
            || self.command(),
            &["ls-tree", "-r", commit],
            paths,
            cancelled,
        )?;
        let found = found.iter().filter_map(|line| line.split_once('\t'));
        let found = found.map(|(entry, path)| (path.to_owned(), entry.to_owned()));
        // Whole names only: a folder may have the name of a file.
        Ok(found.filter(|(path, _)| paths.contains(path)).collect())
    }

    /// The tree of a commit once these lines are read, or of these lines alone.
    fn tree_with(
        &self,
        commit: Option<&str>,
        lines: Vec<String>,
        cancelled: &AtomicBool,
    ) -> Result<String, GitFailure> {
        let index = self.other_index()?;
        let mut command = self.command_on(&index.0);
        command.args(["read-tree", commit.unwrap_or("--empty")]);
        self.launch(&mut command, None, cancelled)?;
        let mut command = self.command_on(&index.0);
        command.args(["update-index", "-z", "--index-info"]);
        let lines: String = lines.iter().map(|line| format!("{line}\0")).collect();
        self.launch(&mut command, Some(lines.into_bytes()), cancelled)?;
        let mut command = self.command_on(&index.0);
        let [_, tree] = self.launch_output(command.arg("write-tree"), None, cancelled, true)?;
        Ok(tree.trim().to_owned())
    }

    /// A commit on no branch, that git erases some day.
    fn passing_commit(
        &self,
        tree: &str,
        parents: &[&str],
        cancelled: &AtomicBool,
    ) -> Result<String, GitFailure> {
        let mut command = self.command();
        command.envs(NOBODY).args(["commit-tree", tree]);
        for parent in parents {
            command.args(["-p", parent]);
        }
        let message = Some(b"Files of a stash".to_vec());
        let [_, id] = self.launch_output(&mut command, message, cancelled, true)?;
        Ok(id.trim().to_owned())
    }
}
