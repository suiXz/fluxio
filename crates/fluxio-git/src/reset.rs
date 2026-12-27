//! Puts the current branch on another commit, keeping what it takes to undo it.

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use crate::actions::{Git, GitAction, GitFailure, GitProblem, check_id, check_names};
use crate::delete_branches::{BranchAt, NotDeleted};
use crate::discard::Discarded;
use crate::finish_flow::FinishedFlow;

/// Names are arguments: a command line only holds so many.
const NAMES_AT_ONCE: usize = 500;

/// What becomes of the changes of the commits that leave the branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    /// Kept, staged.
    Soft,
    /// Kept, not staged.
    Mixed,
    /// Taken out of the files; refused when an uncommitted change would be lost.
    Keep,
    /// Taken out of the files, with every uncommitted change.
    Hard,
}

impl ResetMode {
    pub const ALL: [ResetMode; 4] = [
        ResetMode::Soft,
        ResetMode::Mixed,
        ResetMode::Keep,
        ResetMode::Hard,
    ];

    /// The option of `git reset`.
    pub fn flag(self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Keep => "--keep",
            ResetMode::Hard => "--hard",
        }
    }
}

/// What was there before an action, for its undo: objects git keeps for a while, on no branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Tree of the index before the action; none when git cannot write it.
    pub index: Option<String>,
    /// Tree of the index right after it.
    pub index_after: Option<String>,
    /// Commit of the uncommitted changes a hard reset erased, made like a stash.
    pub changes: Option<String>,
    /// What a deleted branch followed.
    pub upstream: Option<Followed>,
    /// How a dropped stash was named.
    pub message: Option<String>,
    /// The stash just made of a few files.
    pub stashed: Option<CommitId>,
    /// The commit of a stash under its new name.
    pub renamed: Option<CommitId>,
    /// The files whose changes were discarded.
    pub discarded: Vec<Discarded>,
    /// The patch to put in the clipboard.
    pub patch: Option<String>,
    /// The branches deleted together, with what they followed.
    pub gone: Vec<BranchAt>,
    pub not_deleted: Vec<NotDeleted>,
    /// What finishing a branch of GitFlow did.
    pub flow: Option<Box<FinishedFlow>>,
    /// The files taken from a commit were already so in the last one.
    pub same: bool,
}

/// A remote and its branch, as the settings of git write them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Followed {
    pub remote: String,
    pub merge: String,
}

impl Kept {
    /// Whether a reset can be undone: the staged files are lost without the index.
    pub fn undoes(&self, mode: ResetMode) -> bool {
        mode != ResetMode::Mixed || (self.index.is_some() && self.index_after.is_some())
    }
}

impl Git {
    /// Runs an action, and gives what its undo needs.
    pub fn run_keeping(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<Kept, GitFailure> {
        check_names(action)?;
        let mut kept = Kept::default();
        if let GitAction::ExportPatch { what, to } = action {
            kept.patch = self.told(action, |git| git.export_patch(what, to, cancelled))?;
            return Ok(kept);
        }
        if let GitAction::DeleteBranches { branches } = action {
            (kept.gone, kept.not_deleted) = self.delete_branches(branches, cancelled)?;
            return Ok(kept);
        }
        if action.ends_flow() {
            kept.flow = self
                .told(action, |git| git.finish_flow(action, cancelled))?
                .map(Box::new);
            return Ok(kept);
        }
        let resets = matches!(action, GitAction::ResetBranch { .. });
        if resets {
            kept.index = self.index_tree();
        }
        if let GitAction::ResetBranch {
            to,
            mode: ResetMode::Hard,
            replaced,
            ..
        } = action
        {
            self.check_hard(to, replaced)?;
            kept.changes = self.put_changes_away(cancelled)?;
        }
        match action {
            GitAction::Delete { branch, .. } => kept.upstream = self.followed_by(branch),
            GitAction::StashDrop { stash } => kept.message = self.stash_message(stash),
            _ => {}
        }
        kept.discarded = self.keep_discarded(action, cancelled)?;
        let done = self.run_until(action, cancelled);
        if !kept.discarded.is_empty() {
            self.settle_discarded(&mut kept.discarded, cancelled)?;
            if done.is_err() {
                // All of them or none.
                let _ = self.bring_back(&kept.discarded, &AtomicBool::new(false));
            }
        }
        done?;
        if resets {
            kept.index_after = self.index_tree();
        }
        if matches!(action, GitAction::StashPush { paths, .. } if !paths.is_empty()) {
            kept.stashed = self.read(&["rev-parse", "refs/stash"]).map(CommitId::new);
        }
        if let GitAction::RenameStash { stash, name } = action {
            kept.renamed = self.renamed_stash(stash, name).ok();
        }
        if let GitAction::TakeVersion { paths, .. } = action {
            kept.same = self
                .changed_here(paths, cancelled)
                .is_ok_and(|changed| changed.is_empty());
        }
        Ok(kept)
    }

    pub(crate) fn followed_by(&self, branch: &str) -> Option<Followed> {
        let setting = |name: &str| {
            let key = format!("branch.{branch}.{name}");
            self.read(&["config", "--get", &key])
        };
        Some(Followed {
            remote: setting("remote")?,
            merge: setting("merge")?,
        })
    }

    fn stash_message(&self, stash: &CommitId) -> Option<String> {
        let list = self.read(&["stash", "list", "--format=%H %gs"])?;
        let mut names = list.lines().filter_map(|line| line.split_once(' '));
        let (_, message) = names.find(|(id, _)| *id == stash.as_str())?;
        Some(message.to_owned())
    }

    /// Makes a branch follow the remote one it followed, even one that is gone.
    pub(crate) fn follow_again(
        &self,
        branch: &str,
        followed: Option<&Followed>,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let Some(Followed { remote, merge }) = followed else {
            return Ok(());
        };
        for (name, value) in [("remote", remote), ("merge", merge)] {
            let key = format!("branch.{branch}.{name}");
            self.step(&["config", &key, value], cancelled)?;
        }
        Ok(())
    }

    /// Writes the index as a tree, which changes neither the index nor the files.
    fn index_tree(&self) -> Option<String> {
        self.read(&["write-tree"])
    }

    /// Brings the branch back from `from` to `to`, with the index it had.
    pub(crate) fn undo_reset(
        &self,
        [from, to]: [&CommitId; 2],
        mode: ResetMode,
        kept: &Kept,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let same_index = kept.index_after.is_some() && kept.index_after == self.index_tree();
        // Files staged since would be lost with the old index.
        if mode == ResetMode::Mixed && !same_index {
            return Err(GitProblem::IndexChanged.into());
        }
        let flag = match mode {
            ResetMode::Soft | ResetMode::Mixed => "--soft",
            ResetMode::Keep | ResetMode::Hard => "--keep",
        };
        if let Some(changes) = &kept.changes {
            self.check_untouched(changes)?;
        }
        if from != to {
            self.step(&["reset", flag, to.as_str()], cancelled)?;
        }
        if let Some(changes) = &kept.changes {
            let back = ["stash", "apply", "--index", "--quiet", changes];
            if let Err(failure) = self.step(&back, cancelled) {
                // All or nothing: the branch goes where it was again.
                let _ = self.step(&["reset", "--keep", from.as_str()], cancelled);
                return Err(failure);
            }
            return Ok(());
        }
        if let Some(index) = kept.index.as_deref()
            && same_index
            && mode != ResetMode::Soft
        {
            self.step(&["read-tree", index], cancelled)?;
            // Only sizes and dates: files that differ are not a failure.
            let _ = self.step(&["update-index", "-q", "--refresh"], cancelled);
        }
        Ok(())
    }

    /// Files git does not follow that a hard reset to `to` would replace for good, even ignored.
    pub fn replaced_by(&self, to: &CommitId) -> Result<Vec<String>, GitFailure> {
        check_id(to)?;
        // Of the files of a commit, the ones the index does not have.
        let absent = |commit: &str| {
            let options = ["--name-only", "--no-renames", "--diff-filter=D", "-z"];
            let mut args = vec!["diff", "--cached", "--no-ext-diff"];
            args.extend(options);
            args.extend([commit, "--"]);
            self.names(&args)
        };
        // A file only taken out of the index goes with the other changes.
        let known: HashSet<String> = absent("HEAD")?.into_iter().collect();
        let mut replaced = BTreeSet::new();
        let mut folders = BTreeSet::new();
        for path in absent(to.as_str())? {
            if known.contains(&path) {
                continue;
            }
            match self.root.join(&path).symlink_metadata() {
                Ok(found) if found.is_dir() => folders.extend([path]),
                Ok(_) => replaced.extend([path]),
                // A file may stand where a folder of the path has to be.
                Err(_) => folders.extend(self.file_above(&path)),
            }
        }
        let folders: Vec<String> = folders.into_iter().collect();
        replaced.extend(self.not_followed(&folders)?);
        Ok(replaced.into_iter().collect())
    }

    /// Files git does not follow at these paths or under them, the ignored ones too.
    fn not_followed(&self, paths: &[String]) -> Result<Vec<String>, GitFailure> {
        let mut found = Vec::new();
        for paths in paths.chunks(NAMES_AT_ONCE) {
            let mut args = vec!["--literal-pathspecs", "ls-files", "--others", "-z", "--"];
            args.extend(paths.iter().map(String::as_str));
            found.extend(self.names(&args)?);
        }
        Ok(found)
    }

    /// The file that stands where a folder of `path` has to be.
    pub(crate) fn file_above(&self, path: &str) -> Option<String> {
        let above = path.match_indices('/').map(|(end, _)| &path[..end]);
        let is_file = |path: &&str| {
            let found = self.root.join(path).symlink_metadata();
            found.is_ok_and(|found| !found.is_dir())
        };
        above.into_iter().find(is_file).map(str::to_owned)
    }

    /// Refuses a hard reset that would lose more than what was shown, or that has no undo.
    fn check_hard(&self, to: &CommitId, shown: &[String]) -> Result<(), GitFailure> {
        let new = self.replaced_by(to)?;
        if new.iter().any(|file| !shown.contains(file)) {
            return Err(GitProblem::FilesInTheWay(new).into());
        }
        // `git add --intent-to-add` leaves files that a stash cannot take.
        let empty = self.names(&["diff", "--name-only", "--diff-filter=A", "-z"])?;
        match empty.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::IntentToAdd(empty).into()),
        }
    }

    /// Commits the uncommitted changes on no branch, without touching them; none when there are
    /// not any.
    fn put_changes_away(&self, cancelled: &AtomicBool) -> Result<Option<String>, GitFailure> {
        let mut command = self.command();
        command.args(["stash", "create"]);
        let [_, said] = self.launch_output(&mut command, None, cancelled, true)?;
        let id = said.trim();
        Ok((!id.is_empty()).then(|| id.to_owned()))
    }

    /// Refuses to bring changes back over files changed since.
    fn check_untouched(&self, changes: &str) -> Result<(), GitFailure> {
        let (parent, index) = (format!("{changes}^1"), format!("{changes}^2"));
        let changed = self.changed_files(true)?;
        let mut erased = BTreeSet::new();
        for side in [changes, &index] {
            erased.extend(self.names(&[
                "diff",
                "--name-only",
                "--no-renames",
                "--ignore-submodules=all",
                "-z",
                &parent,
                side,
                "--",
            ])?);
        }
        // Git would write over an ignored file without a word.
        let paths = erased.iter().flat_map(|file| {
            let above = self.file_above(file);
            [Some(file.clone()), above].into_iter().flatten()
        });
        let mut both: BTreeSet<String> = self
            .not_followed(&paths.collect::<Vec<_>>())?
            .into_iter()
            .collect();
        both.extend(erased.into_iter().filter(|file| changed.contains(file)));
        match both.is_empty() {
            true => Ok(()),
            false => Err(GitProblem::ChangedSince(both.into_iter().collect()).into()),
        }
    }

    /// Names a command prints, each ended by NUL.
    fn names(&self, args: &[&str]) -> Result<Vec<String>, GitFailure> {
        let said = self.output(args, None)?;
        let names = said.split('\0').filter(|name| !name.is_empty());
        Ok(names.map(str::to_owned).collect())
    }

    fn step(&self, args: &[&str], cancelled: &AtomicBool) -> Result<(), GitFailure> {
        self.launch_output(self.command().args(args), None, cancelled, false)
            .map(drop)
    }
}
