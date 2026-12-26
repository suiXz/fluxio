//! Puts a few files aside and leaves the others alone, staged ones included.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::actions::{Git, GitAction, GitFailure, GitProblem};

/// Index the stash is made with, in the git directory.
const INDEX_FILE: &str = "fluxio-stash-index";
/// Names are arguments: a command line only holds so many.
const NAMES_AT_ONCE: usize = 500;

/// A copy of the index, deleted with the value.
pub(crate) struct OtherIndex(pub(crate) PathBuf);

impl Drop for OtherIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Git {
    /// Stashes `paths` alone. Git puts every staged file in a stash, whatever it is asked for:
    /// it is given an index where nothing is staged.
    pub(crate) fn stash_files(
        &self,
        message: &str,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let index = self.index_of_head(cancelled)?;
        let taken = self.on_disk(&index.0, paths, cancelled)?;
        self.check_stashed(paths, &taken, cancelled)?;
        if taken.is_empty() {
            return Err(GitProblem::NothingToStash.into());
        }
        let mut stash = self.command_on(&index.0);
        // Files named one by one: `--all` only lets an ignored one that was staged go too.
        stash.args(["--literal-pathspecs", "stash", "push", "--all"]);
        if !message.is_empty() {
            stash.args(["--message", message]);
        }
        stash.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        let names: Vec<&str> = taken.iter().map(String::as_str).collect();
        let input = names.join("\0").into_bytes();
        self.launch_output(&mut stash, Some(input), cancelled, false)?;
        let unstage = GitAction::Unstage {
            paths: taken.into_iter().collect(),
        };
        self.run(&unstage)
            .map_err(|_| GitProblem::StashedButStaged.into())
    }

    /// Where the git directory has a file.
    fn git_file(&self, name: &str) -> Result<PathBuf, GitFailure> {
        let path = self.read(&["rev-parse", "--git-path", name]);
        path.map(|path| self.root.join(path))
            .ok_or_else(GitFailure::default)
    }

    /// The place of an index apart; one left by a crash is erased.
    pub(crate) fn other_index(&self) -> Result<OtherIndex, GitFailure> {
        let other = OtherIndex(self.git_file(INDEX_FILE)?);
        let _ = std::fs::remove_file(&other.0);
        Ok(other)
    }

    /// Copies the index, then takes everything staged out of the copy. The copy keeps what git
    /// knows of the other files: it does not read them again.
    fn index_of_head(&self, cancelled: &AtomicBool) -> Result<OtherIndex, GitFailure> {
        // Without any index, git starts from nothing.
        let (index, other) = (self.git_file("index")?, self.other_index()?);
        if index.exists() {
            copy_index(&index, &other.0).map_err(|err| {
                GitProblem::CannotRun(index.display().to_string(), err.to_string())
            })?;
        }
        let mut command = self.command_on(&other.0);
        command.args(["read-tree", "--reset", "HEAD"]);
        self.launch_output(&mut command, None, cancelled, false)?;
        Ok(other)
    }

    /// The files of `paths` that are not on disk as in the last commit.
    fn on_disk(
        &self,
        index: &Path,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<BTreeSet<String>, GitFailure> {
        const CHANGED: &[&str] = &[
            "diff",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "--ignore-submodules=all",
        ];
        const NEW: &[&str] = &["ls-files", "--others"];
        let mut found = self.among(|| self.command_on(index), CHANGED, paths, cancelled)?;
        found.extend(self.among(|| self.command_on(index), NEW, paths, cancelled)?);
        // Whole names only: a folder may stand where a file was.
        found.retain(|path| paths.contains(path));
        Ok(found)
    }

    /// Refuses files whose changes would be lost: only the index has them, or they are in conflict.
    fn check_stashed(
        &self,
        paths: &[String],
        taken: &BTreeSet<String>,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        const STAGED: &[&str] = &["diff", "--cached", "--name-only", "--no-renames"];
        const CONFLICTS: &[&str] = &["diff", "--name-only", "--diff-filter=U"];
        let staged = self.among(|| self.command(), STAGED, paths, cancelled)?;
        let mut lost: BTreeSet<String> = staged.difference(taken).cloned().collect();
        lost.extend(self.among(|| self.command(), CONFLICTS, paths, cancelled)?);
        match lost.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::CannotStash(lost.into_iter().collect()).into()),
        }
    }

    /// What a command lists about `paths`.
    pub(crate) fn among(
        &self,
        command: impl Fn() -> Command,
        args: &[&str],
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<BTreeSet<String>, GitFailure> {
        let mut found = BTreeSet::new();
        for paths in paths.chunks(NAMES_AT_ONCE) {
            let mut command = command();
            command
                .arg("--literal-pathspecs")
                .args(args)
                .args(["-z", "--"])
                .args(paths);
            let [_, said] = self.launch_output(&mut command, None, cancelled, true)?;
            let names = said.split('\0').filter(|name| !name.is_empty());
            found.extend(names.map(str::to_owned));
        }
        Ok(found)
    }

    pub(crate) fn command_on(&self, index: &Path) -> Command {
        let mut command = self.command();
        command.env("GIT_INDEX_FILE", index);
        command
    }
}

/// Copies an index with its time: git reads again the files changed as late as it, whose size may
/// not tell that they did.
pub(crate) fn copy_index(from: &Path, to: &Path) -> std::io::Result<()> {
    let time = from.metadata()?.modified()?;
    std::fs::copy(from, to)?;
    let copy = std::fs::OpenOptions::new().write(true).open(to)?;
    copy.set_modified(time)
}
