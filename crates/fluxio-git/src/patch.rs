//! Writing changes in a patch: a file that git, or anybody, can apply elsewhere.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::{ChangeArea, CommitId, DiffSource};

use crate::actions::{Git, GitFailure, GitProblem};
use crate::discard::{beside, unusable};
use crate::hook_run::private_folder;
use crate::partial_stash::copy_index;
use crate::process::{self, Stop};

/// What a patch holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchOf {
    /// Whole commits, the oldest first, with their messages and their authors.
    Commits(Vec<CommitId>),
    /// How files differ between two versions; all of them without `paths`. A renamed file has both
    /// its names there.
    Files {
        source: DiffSource,
        paths: Vec<String>,
    },
    /// Everything that is not committed, staged or not.
    Uncommitted { paths: Vec<String> },
}

/// Where a patch goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchTo {
    /// Replaced once the patch is ready.
    File(PathBuf),
    /// One file for each commit, next to what is there.
    Folder(PathBuf),
    /// Given back in `Kept::patch`.
    Clipboard,
}

/// Whatever the settings of the user, a patch must be one that git can apply.
const FORMAT: [&str; 7] = [
    "--binary",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "-U3",
];

/// The same for the message of a commit.
const MAIL: [&str; 11] = [
    "--no-attach",
    "--no-signoff",
    "--no-cover-letter",
    "--no-thread",
    "--no-numbered",
    "--no-to",
    "--no-cc",
    "--no-add-header",
    "--no-from",
    "--no-notes",
    "--subject-prefix=PATCH",
];

/// A folder of this computer that goes away with this.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Result<Self, GitFailure> {
        let folder = private_folder().map(Self);
        folder.ok_or_else(|| unusable(std::io::ErrorKind::PermissionDenied.into()))
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// A folder inside it, made when it is not there.
    pub(crate) fn folder(&self, name: &str) -> Result<PathBuf, GitFailure> {
        let folder = self.path(name);
        std::fs::create_dir_all(&folder).map_err(unusable)?;
        Ok(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Git {
    /// The text of the patch when it goes to the clipboard.
    pub(crate) fn export_patch(
        &self,
        what: &PatchOf,
        to: &PatchTo,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, GitFailure> {
        match to {
            PatchTo::File(to) => {
                let ready = beside(to)?;
                let written = self
                    .write_patch(what, &ready, cancelled)
                    .and_then(|()| std::fs::rename(&ready, to).map_err(unusable));
                if written.is_err() {
                    let _ = std::fs::remove_file(&ready);
                }
                written.map(|()| None)
            }
            PatchTo::Folder(to) => self.write_patches(what, to, cancelled).map(|()| None),
            PatchTo::Clipboard => {
                let scratch = Scratch::new()?;
                let file = scratch.0.join("patch");
                self.write_patch(what, &file, cancelled)?;
                let text = std::fs::read(&file).map_err(unusable)?;
                let text = String::from_utf8(text).map_err(|_| GitProblem::PatchNotText)?;
                Ok(Some(text))
            }
        }
    }

    fn write_patch(
        &self,
        what: &PatchOf,
        file: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        File::create_new(file).map_err(unusable)?;
        match what {
            PatchOf::Commits(commits) => commits.iter().try_for_each(|commit| {
                let mut command = self.mail();
                command.arg("--stdout").arg(commit.as_str());
                add_output(&mut command, file, cancelled)
            }),
            PatchOf::Uncommitted { paths } => {
                let head = self.read(&["rev-parse", "--verify", "--quiet", "HEAD"]);
                let from = head.unwrap_or_else(|| self.empty_tree());
                self.write_from(&from, &[], paths, file, cancelled)
            }
            PatchOf::Files { source, paths } => match source {
                DiffSource::Commit(id) => self.write_changes_of(id, paths, file, cancelled),
                DiffSource::Between(base, target) => {
                    let mut command = self.diff(&[base.as_str(), target.as_str()], paths);
                    add_output(&mut command, file, cancelled)
                }
                DiffSource::Now { from, backwards } => {
                    let way: &[&str] = if *backwards { &["-R"] } else { &[] };
                    self.write_from(from.as_str(), way, paths, file, cancelled)
                }
                DiffSource::Working(ChangeArea::Staged) => {
                    self.check_settled()?;
                    add_output(&mut self.diff(&["--cached"], paths), file, cancelled)
                }
                DiffSource::Working(ChangeArea::Unstaged) => {
                    self.check_settled()?;
                    let scratch = Scratch::new()?;
                    let index = self.index_with_new_files(&scratch, cancelled)?;
                    let mut command = self.diff(&[], paths);
                    command.env("GIT_INDEX_FILE", index);
                    add_output(&mut command, file, cancelled)
                }
            },
        }
    }

    /// One file for each commit, named by git from their numbers and titles.
    fn write_patches(
        &self,
        what: &PatchOf,
        to: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let PatchOf::Commits(commits) = what else {
            let file = free_name(to, "changes.patch");
            return self.write_patch(what, &file, cancelled);
        };
        let scratch = Scratch::new()?;
        for (i, commit) in commits.iter().enumerate() {
            let mut command = self.mail();
            command.arg(format!("--start-number={}", i + 1));
            command.arg("--suffix=.patch").arg("-o").arg(&scratch.0);
            command.arg(commit.as_str());
            process::run(&mut command, None, cancelled, false, Stop::Kill, |_| {})?;
        }
        let made = std::fs::read_dir(&scratch.0).map_err(unusable)?;
        for file in made {
            let file = file.map_err(unusable)?;
            let place = free_name(to, &file.file_name().to_string_lossy());
            // Not renamed: the folder may be on another disk.
            std::fs::copy(file.path(), place).map_err(unusable)?;
        }
        Ok(())
    }

    /// What a commit changes; a stash also has its new files.
    fn write_changes_of(
        &self,
        id: &CommitId,
        paths: &[String],
        file: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let parents = self.read(&["rev-list", "--parents", "-n1", id.as_str(), "--"]);
        let parents = parents.unwrap_or_default();
        let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
        let empty = self.empty_tree();
        let base = parents.first().copied().unwrap_or(&empty);
        add_output(&mut self.diff(&[base, id.as_str()], paths), file, cancelled)?;
        let [_, _, new] = parents.as_slice() else {
            return Ok(());
        };
        let of_new = self.read(&["rev-list", "--parents", "-n1", new, "--"]);
        let is_stash = of_new.is_some_and(|line| line.split_whitespace().count() == 1);
        match is_stash {
            true => add_output(&mut self.diff(&[&empty, new], paths), file, cancelled),
            false => Ok(()),
        }
    }

    /// From a commit, or a tree, to the files on disk.
    fn write_from(
        &self,
        from: &str,
        way: &[&str],
        paths: &[String],
        file: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        self.check_settled()?;
        let scratch = Scratch::new()?;
        let index = self.index_with_new_files(&scratch, cancelled)?;
        let args: Vec<&str> = way.iter().copied().chain([from]).collect();
        let mut command = self.diff(&args, paths);
        command.env("GIT_INDEX_FILE", index);
        add_output(&mut command, file, cancelled)
    }

    /// Git leaves the new files out of a diff, unless the index names them: a copy of it does.
    pub(crate) fn index_with_new_files(
        &self,
        scratch: &Scratch,
        cancelled: &AtomicBool,
    ) -> Result<PathBuf, GitFailure> {
        let copy = scratch.0.join("index");
        let index = self.read(&["rev-parse", "--git-path", "index"]);
        let index = self.root.join(index.unwrap_or_else(|| ".git/index".into()));
        if index.is_file() {
            copy_index(&index, &copy).map_err(unusable)?;
        }
        let list = ["ls-files", "--others", "--exclude-standard", "-z"];
        let said = self.command().args(list).output().map_err(unusable)?;
        // A repository in a folder of this one is not a file.
        let new = said.stdout.split_inclusive(|byte| *byte == 0);
        let new: Vec<u8> = new
            .filter(|name| !name.ends_with(b"/\0"))
            .flatten()
            .copied()
            .collect();
        if new.is_empty() {
            return Ok(copy);
        }
        let mut command = self.command();
        command.env("GIT_INDEX_FILE", &copy).args([
            "--literal-pathspecs",
            "add",
            "--intent-to-add",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ]);
        process::run(
            &mut command,
            Some(new),
            cancelled,
            false,
            Stop::Kill,
            |_| {},
        )?;
        Ok(copy)
    }

    /// A file in conflict has no version to give.
    fn check_settled(&self) -> Result<(), GitFailure> {
        match self.conflicts().is_empty() {
            true => Ok(()),
            false => Err(GitProblem::PatchInConflict.into()),
        }
    }

    pub(crate) fn empty_tree(&self) -> String {
        // Its input is empty: this is the tree without any file.
        self.read(&["hash-object", "-t", "tree", "--stdin"])
            .unwrap_or_else(|| "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into())
    }

    fn diff(&self, args: &[&str], paths: &[String]) -> Command {
        let mut command = self.command();
        command
            .args(["--literal-pathspecs", "diff"])
            .args(FORMAT)
            .args(["-M", "--submodule=short", "--ignore-submodules=dirty"])
            .args(args)
            .arg("--")
            .args(paths);
        command
    }

    /// The start of the command that writes a commit; its name goes at the end.
    fn mail(&self) -> Command {
        let mut command = self.command();
        command.args(["format-patch", "-1"]).args(FORMAT).args(MAIL);
        command
    }
}

/// Runs git, whose output goes at the end of a file, whatever its size.
fn add_output(
    command: &mut Command,
    file: &Path,
    cancelled: &AtomicBool,
) -> Result<(), GitFailure> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(GitFailure::default());
    }
    let out = OpenOptions::new().append(true).open(file);
    command
        .stdout(out.map_err(unusable)?)
        .stderr(Stdio::piped());
    let said = command.output().map_err(unusable)?;
    match said.status.success() {
        true => Ok(()),
        false => Err(GitFailure {
            message: String::from_utf8_lossy(&said.stderr).trim().to_owned(),
            ..Default::default()
        }),
    }
}

/// A place in a folder where nothing is: "a.patch", else "a (2).patch".
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "patch"));
    let names = (2..).map(|i| format!("{stem} ({i}).{extension}"));
    let mut places = std::iter::once(name.to_owned())
        .chain(names)
        .map(|name| folder.join(name));
    places
        .find(|place| place.symlink_metadata().is_err())
        .unwrap_or_else(|| folder.join(name))
}
