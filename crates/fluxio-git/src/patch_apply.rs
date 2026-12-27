//! Applying a patch: what it holds, whether it fits here, then its commits or only its files.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::{ChangeStatus, FileChange, OperationKind};

use crate::actions::{Git, GitAction, GitFailure, GitProblem};
use crate::discard::unusable;
use crate::partial_stash::copy_index;
use crate::patch::Scratch;
use crate::signing;

/// More than any patch: it is held whole in memory.
const LARGEST: u64 = 256 * 1024 * 1024;

/// Whatever the settings: spaces at the end of a line are what the author wrote.
const QUIET: &str = "--whitespace=nowarn";

/// The text of a patch, read once: what is shown is what is applied.
#[derive(Clone, PartialEq, Eq)]
pub struct PatchText(Arc<[u8]>);

impl fmt::Debug for PatchText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PatchText({} bytes)", self.0.len())
    }
}

impl PatchText {
    pub fn new(mut bytes: Vec<u8>) -> Self {
        let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        let first = start.split(|byte| *byte == b'\n').next();
        // The names in its headers never end so: a program changed every line on the way.
        if first.is_some_and(|line| line.ends_with(b"\r")) {
            let mut text = Vec::with_capacity(start.len());
            for line in start.split_inclusive(|byte| *byte == b'\n') {
                match line.strip_suffix(b"\r\n") {
                    Some(line) => text.extend(line.iter().chain(b"\n")),
                    None => text.extend(line),
                }
            }
            bytes = text;
        } else if start.len() != bytes.len() {
            bytes = start.to_vec();
        }
        Self(bytes.into())
    }
}

/// What a patch holds, and what it would do here.
#[derive(Clone, Debug)]
pub struct ReadPatch {
    pub text: PatchText,
    /// None for a diff without any commit.
    pub commits: Vec<PatchCommit>,
    /// Every change, the ones of the first commit first.
    pub files: Vec<FileChange>,
    /// Making the commits.
    pub as_commits: Fit,
    /// Only changing the files.
    pub as_files: Fit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchCommit {
    pub title: String,
    pub author: String,
    pub files: usize,
    pub additions: u32,
    pub deletions: u32,
}

/// Whether a patch applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    Clean,
    /// Files to resolve.
    Conflicts(Vec<String>),
    Refused(GitProblem),
}

/// A commit of a patch, as git takes it out of it.
struct Mail {
    title: String,
    author: String,
    diff: Vec<u8>,
}

impl Git {
    /// Reads a patch and tries it apart from the repository, which stays as it is.
    pub fn read_patch(&self, file: &Path, cancelled: &AtomicBool) -> Result<ReadPatch, GitFailure> {
        let size = file.metadata().map_err(unusable)?.len();
        if size > LARGEST {
            return Err(GitProblem::PatchUnreadable.into());
        }
        let text = PatchText::new(std::fs::read(file).map_err(unusable)?);
        let scratch = Scratch::new()?;
        let mails = self.mails(&text, &scratch, cancelled)?;
        let mut files = Vec::new();
        let mut commits = Vec::new();
        for mail in &mails {
            let changes = self.changes_in(&mail.diff, cancelled)?;
            commits.push(PatchCommit {
                title: mail.title.clone(),
                author: mail.author.clone(),
                files: changes.len(),
                additions: changes.iter().map(|change| change.additions).sum(),
                deletions: changes.iter().map(|change| change.deletions).sum(),
            });
            files.extend(changes);
        }
        if mails.is_empty() {
            files = self.changes_in(&text.0, cancelled)?;
        }
        if files.is_empty() {
            return Err(GitProblem::PatchUnreadable.into());
        }
        let changed = self.changed_files(true)?;
        let as_files = self.fit_files(&text, &files, &changed, &scratch, cancelled)?;
        let as_commits = match mails.is_empty() {
            true => as_files.clone(),
            false => self.fit_commits(&mails, &files, &scratch, cancelled)?,
        };
        Ok(ReadPatch {
            text,
            commits,
            files,
            as_commits,
            as_files,
        })
    }

    /// The commits of a patch; none when it is only a diff.
    fn mails(
        &self,
        text: &PatchText,
        scratch: &Scratch,
        cancelled: &AtomicBool,
    ) -> Result<Vec<Mail>, GitFailure> {
        let folder = scratch.folder("mails")?;
        let mut split = self.command();
        split.args(["mailsplit", "-b", "--keep-cr"]);
        split.arg(format!("-o{}", folder.display()));
        // What it cannot split holds no commit.
        if let Err(failure) = self.launch(&mut split, Some(text.0.to_vec()), cancelled) {
            return match cancelled.load(Ordering::Relaxed) {
                true => Err(failure),
                false => Ok(Vec::new()),
            };
        }
        let made = std::fs::read_dir(&folder).map_err(unusable)?;
        let mut made: Vec<_> = made.flatten().map(|file| file.path()).collect();
        made.sort();
        let (message, diff) = (scratch.path("message"), scratch.path("diff"));
        let mut mails = Vec::new();
        for file in made {
            let mail = std::fs::read(&file).map_err(unusable)?;
            let mut read = self.command();
            read.args(["mailinfo", "--encoding=UTF-8", "--no-scissors"]);
            read.args([&message, &diff]);
            let told = self.launch_output(&mut read, Some(mail), cancelled, true);
            let Ok([_, said]) = told else {
                return Ok(Vec::new());
            };
            let field = |name: &str| {
                let mut lines = said.lines();
                let found = lines.find_map(|line| line.strip_prefix(name));
                found.unwrap_or_default().trim().to_owned()
            };
            let (author, email) = (field("Author:"), field("Email:"));
            if author.is_empty() && email.is_empty() {
                return Ok(Vec::new());
            }
            mails.push(Mail {
                title: field("Subject:"),
                author: if author.is_empty() { email } else { author },
                diff: std::fs::read(&diff).map_err(unusable)?,
            });
        }
        Ok(mails)
    }

    /// The files a diff changes; none when git does not find any diff.
    fn changes_in(
        &self,
        diff: &[u8],
        cancelled: &AtomicBool,
    ) -> Result<Vec<FileChange>, GitFailure> {
        let mut command = self.command();
        command.args(["-c", "core.quotePath=false", "apply"]);
        command.args(["--numstat", "--summary", "-z", QUIET, "-"]);
        let told = self.launch_output(&mut command, Some(diff.to_vec()), cancelled, true);
        match told {
            Ok([_, said]) => Ok(changes(&said, &String::from_utf8_lossy(diff))),
            Err(failure) if cancelled.load(Ordering::Relaxed) => Err(failure),
            Err(_) => Ok(Vec::new()),
        }
    }

    /// What `git am` would do, commit after commit, on an index apart.
    fn fit_commits(
        &self,
        mails: &[Mail],
        files: &[FileChange],
        scratch: &Scratch,
        cancelled: &AtomicBool,
    ) -> Result<Fit, GitFailure> {
        if !self.staged().is_empty() {
            return Ok(Fit::Refused(GitProblem::StagedChanges));
        }
        let over = touched(files, &self.changed_files(false)?);
        if !over.is_empty() {
            return Ok(Fit::Refused(GitProblem::PatchOverChanges(over)));
        }
        let index = scratch.path("commits-index");
        self.copy_of_index(&index)?;
        for mail in mails {
            let fit = self.try_apart(&mail.diff, &index, scratch, cancelled)?;
            if fit != Fit::Clean {
                return Ok(fit);
            }
        }
        Ok(Fit::Clean)
    }

    /// What `git apply` would do to the files on disk.
    fn fit_files(
        &self,
        text: &PatchText,
        files: &[FileChange],
        changed: &HashSet<String>,
        scratch: &Scratch,
        cancelled: &AtomicBool,
    ) -> Result<Fit, GitFailure> {
        let mut check = self.command();
        check.args(["apply", "--check", QUIET, "-"]);
        let checked = self.launch(&mut check, Some(text.0.to_vec()), cancelled);
        let Err(failure) = checked else {
            return Ok(Fit::Clean);
        };
        if cancelled.load(Ordering::Relaxed) {
            return Err(failure);
        }
        let over = touched(files, changed);
        if !over.is_empty() {
            return Ok(Fit::Refused(GitProblem::PatchOverChanges(over)));
        }
        let index = scratch.path("files-index");
        self.copy_of_index(&index)?;
        let fit = self.try_apart(&text.0, &index, scratch, cancelled)?;
        let twice = |path: &String| files.iter().filter(|file| file.path == *path).count() > 1;
        Ok(match fit {
            // Git would write a conflict inside another.
            Fit::Conflicts(files) if files.iter().any(twice) => {
                Fit::Refused(GitProblem::PatchOneByOne)
            }
            Fit::Clean => Fit::Refused(GitProblem::PatchDoesNotFit),
            fit => fit,
        })
    }

    /// Applies a diff to an index apart, whose new objects go away with it.
    fn try_apart(
        &self,
        diff: &[u8],
        index: &Path,
        scratch: &Scratch,
        cancelled: &AtomicBool,
    ) -> Result<Fit, GitFailure> {
        let objects = scratch.folder("objects")?;
        let known = self.read(&["rev-parse", "--git-path", "objects"]);
        let known = self
            .root
            .join(known.unwrap_or_else(|| ".git/objects".into()));
        let apart = |args: &[&str]| -> Command {
            let mut command = self.command_on(index);
            command.env("GIT_OBJECT_DIRECTORY", &objects);
            command.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &known);
            command.args(args);
            command
        };
        for way in [
            &["apply", "--cached", QUIET, "-"][..],
            &["apply", "--cached", "--3way", QUIET, "-"],
        ] {
            let done = self.launch(&mut apart(way), Some(diff.to_vec()), cancelled);
            match done {
                Ok(()) => return Ok(Fit::Clean),
                Err(failure) if cancelled.load(Ordering::Relaxed) => return Err(failure),
                Err(_) => {}
            }
        }
        let mut list = apart(&["diff", "--name-only", "--diff-filter=U", "-z"]);
        let [_, said] = self.launch_output(&mut list, None, cancelled, true)?;
        Ok(match names(&said) {
            files if files.is_empty() => Fit::Refused(GitProblem::PatchDoesNotFit),
            files => Fit::Conflicts(files),
        })
    }

    fn copy_of_index(&self, to: &Path) -> Result<(), GitFailure> {
        let index = self.read(&["rev-parse", "--git-path", "index"]);
        let index = self.root.join(index.unwrap_or_else(|| ".git/index".into()));
        match index.is_file() {
            true => copy_index(&index, to).map_err(unusable),
            false => Ok(()),
        }
    }

    fn staged(&self) -> Vec<String> {
        let args = ["diff", "--cached", "--name-only", "--no-renames", "-z"];
        names(&self.read(&args).unwrap_or_default())
    }

    pub(crate) fn apply_patch(
        &self,
        action: &GitAction,
        patch: &PatchText,
        commits: bool,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        match commits {
            true => self.apply_commits(action, patch, cancelled),
            false => self.apply_files(action, patch, cancelled),
        }
    }

    fn apply_commits(
        &self,
        action: &GitAction,
        patch: &PatchText,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        if !self.staged().is_empty() {
            return Err(GitProblem::StagedChanges.into());
        }
        let waits = self.under_way().is_some();
        let mut command = self.command();
        command.args(["am", "--3way", "--keep-cr", "--no-scissors"]);
        command.arg(QUIET);
        let Err(failure) = self.launch(&mut command, Some(patch.0.to_vec()), cancelled) else {
            return Ok(());
        };
        let mut failure = self.with_what_is_left(action, failure, false);
        if waits || failure.done || self.under_way() != Some(OperationKind::Patch) {
            return Err(failure);
        }
        // Without any file to resolve, there is nothing to do but go back.
        let never = AtomicBool::new(false);
        self.launch(self.command().args(["am", "--abort"]), None, &never)?;
        let is_told = self.was_refused()
            || signing::explain(&failure.message).is_some()
            || cancelled.load(Ordering::Relaxed);
        if failure.problem.is_none() && !is_told {
            failure.problem = Some(GitProblem::PatchDoesNotFit);
        }
        Err(failure)
    }

    fn apply_files(
        &self,
        action: &GitAction,
        patch: &PatchText,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let text = || Some(patch.0.to_vec());
        let mut plain = self.command();
        plain.args(["apply", QUIET, "-"]);
        let Err(refusal) = self.launch(&mut plain, text(), cancelled) else {
            return Ok(());
        };
        if cancelled.load(Ordering::Relaxed) {
            return Err(refusal);
        }
        let (staged, had_conflicts) = (self.staged(), !self.conflicts().is_empty());
        let mut merging = self.command();
        merging.args(["apply", "--3way", QUIET, "-"]);
        let result = self.launch(&mut merging, text(), cancelled);
        // This way stages what it applied: only the conflicts stay in the index.
        let conflicts = self.conflicts();
        let mut added = self.staged();
        added.retain(|path| !staged.contains(path) && !conflicts.contains(path));
        if !added.is_empty() {
            let mut unstage = self.command();
            unstage.args(["--literal-pathspecs", "reset", "--quiet"]);
            unstage.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
            self.launch(&mut unstage, Some(added.join("\0").into_bytes()), cancelled)?;
        }
        let Err(failure) = result else {
            return Ok(());
        };
        let mut failure = self.with_what_is_left(action, failure, had_conflicts);
        if !failure.done && failure.problem.is_none() {
            failure.problem = Some(GitProblem::PatchDoesNotFit);
        }
        Err(failure)
    }

    /// Takes the changes of a patch out of the files; all of them or none.
    pub(crate) fn take_patch_back(
        &self,
        patch: &PatchText,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let mut command = self.command();
        command.args(["apply", "--reverse", QUIET, "-"]);
        self.launch(&mut command, Some(patch.0.to_vec()), cancelled)
            .map_err(|failure| match cancelled.load(Ordering::Relaxed) {
                true => failure,
                false => GitProblem::PatchChangedSince.into(),
            })
    }
}

/// The files of a patch that are among `changed`, once each.
fn touched(files: &[FileChange], changed: &HashSet<String>) -> Vec<String> {
    let paths = files
        .iter()
        .flat_map(|file| [Some(&file.path), file.old_path.as_ref()]);
    let mut paths: Vec<String> = paths
        .flatten()
        .filter(|path| changed.contains(*path))
        .cloned()
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn names(list: &str) -> Vec<String> {
    let names = list.split('\0').filter(|name| !name.is_empty());
    names.map(str::to_owned).collect()
}

/// Reads what `git apply --numstat --summary -z` says of a diff.
fn changes(said: &str, diff: &str) -> Vec<FileChange> {
    let (lists, summary) = said.rsplit_once('\0').unwrap_or_default();
    // " create mode 100644 name"
    let named = |what: &str| -> HashSet<&str> {
        let lines = summary.lines();
        let rest = lines.filter_map(|line| line.trim_start().strip_prefix(what));
        rest.map(|rest| match rest.strip_prefix("mode ") {
            Some(mode) => mode.split_once(' ').map_or("", |(_, name)| name),
            None => rest,
        })
        .collect()
    };
    let (created, deleted) = (named("create "), named("delete "));
    let mut moved = Vec::new();
    let mut from = None;
    for line in diff.lines() {
        if let Some(name) = line.strip_prefix("rename from ") {
            from = Some(name);
        } else if let (Some(to), Some(from)) = (line.strip_prefix("rename to "), from.take()) {
            moved.push((from, to));
        }
    }
    let entries = lists.split('\0').filter_map(|entry| {
        let mut parts = entry.splitn(3, '\t');
        Some((parts.next()?, parts.next()?, parts.next()?))
    });
    entries
        .map(|(additions, deletions, path)| {
            let old = moved.iter().find(|(_, to)| *to == path);
            FileChange {
                path: path.to_owned(),
                old_path: old.map(|(from, _)| (*from).to_owned()),
                status: match old {
                    Some(_) => ChangeStatus::Renamed,
                    None if created.contains(path) => ChangeStatus::Added,
                    None if deleted.contains(path) => ChangeStatus::Deleted,
                    None => ChangeStatus::Modified,
                },
                additions: additions.parse().unwrap_or(0),
                deletions: deletions.parse().unwrap_or(0),
                is_binary: additions == "-",
                lfs: None,
                is_missing: false,
            }
        })
        .collect()
}
