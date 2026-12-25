//! What is checked before a file is taken from a commit: git writes over anything without a word.

use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use crate::actions::{Git, GitFailure, GitProblem};

impl Git {
    /// Refuses what `git restore` would do in silence: delete a file the commit does not have,
    /// replace a whole folder, or lose changes unless `replace`.
    pub(crate) fn check_taken(
        &self,
        commit: &CommitId,
        paths: &[String],
        replace: bool,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let those = |keep: &dyn Fn(&String) -> bool| -> Vec<String> {
            paths.iter().filter(|path| keep(path)).cloned().collect()
        };
        let absent = those(&|path| {
            let object = format!("{commit}:{path}");
            self.read(&["cat-file", "-t", &object]).as_deref() != Some("blob")
        });
        if !absent.is_empty() {
            return Err(GitProblem::NotInCommit(absent).into());
        }
        let on_disk = |path: &String| self.root.join(path).symlink_metadata();
        let taken = those(&|path| {
            on_disk(path).is_ok_and(|found| found.is_dir()) || self.file_above(path).is_some()
        });
        if !taken.is_empty() {
            return Err(GitProblem::NameTaken(taken).into());
        }
        if replace {
            return Ok(());
        }
        let mut changed = self.changed_here(paths, cancelled)?;
        changed.retain(|path| on_disk(path).is_ok());
        match changed.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::ChangedHere(changed).into()),
        }
    }

    /// Files of `paths` that are not on disk as in the last commit, new and ignored ones too.
    pub(crate) fn changed_here(
        &self,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<Vec<String>, GitFailure> {
        const CHANGED: &[&str] = &[
            "diff",
            "HEAD",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
        ];
        const NEW: &[&str] = &["ls-files", "--others"];
        let mut found = self.among(|| self.command(), CHANGED, paths, cancelled)?;
        found.extend(self.among(|| self.command(), NEW, paths, cancelled)?);
        Ok(found.into_iter().collect())
    }
}
