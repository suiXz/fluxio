//! Discards changes that are not staged, and brings them back: a copy of the files goes first in
//! the objects of git, on no branch.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use fluxio_core::WithoutLines;

use crate::actions::{Git, GitAction, GitFailure, GitProblem};
use crate::host;

/// Names are arguments of `git clean`: a command line only holds so many.
const NAMES_AT_ONCE: usize = 500;

/// Above this, a file is not copied: it would take seconds, and as much room again.
pub const MAX_KEPT: u64 = 100_000_000;

/// A file before and after it was discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discarded {
    pub path: String,
    before: Content,
    after: Content,
}

/// What is at a path, as the id of an object with the same bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    Nothing,
    File {
        id: String,
        is_executable: bool,
    },
    Link {
        id: String,
    },
    /// A folder, or something git does not follow.
    Other,
}

impl Content {
    fn id(&self) -> Option<&str> {
        match self {
            Content::File { id, .. } | Content::Link { id } => Some(id),
            Content::Nothing | Content::Other => None,
        }
    }
}

/// What the user chose to discard in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardedPart {
    Hunk,
    Lines(usize),
}

impl Git {
    /// Copies the files an action is about to discard, but those of `unkept`.
    pub(crate) fn keep_discarded(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<Vec<Discarded>, GitFailure> {
        let paths: Vec<String> = match action {
            GitAction::Discard {
                changed,
                new,
                unkept,
            } => {
                let paths = changed.iter().chain(new);
                paths.filter(|p| !unkept.contains(p)).cloned().collect()
            }
            GitAction::DiscardLines { path, .. } => vec![path.clone()],
            _ => return Ok(Vec::new()),
        };
        let before = self.contents(&paths, true, cancelled)?;
        let files = paths.into_iter().zip(before);
        let files = files.map(|(path, before)| Discarded {
            path,
            before,
            after: Content::Nothing,
        });
        Ok(files.collect())
    }

    /// Takes what is left of the files once they are discarded.
    pub(crate) fn settle_discarded(
        &self,
        files: &mut Vec<Discarded>,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let after = self.contents(&paths, true, cancelled)?;
        for (file, after) in files.iter_mut().zip(after) {
            file.after = after;
        }
        files.retain(|file| file.before != file.after);
        Ok(())
    }

    /// Discards the changes of files, and the new files whole.
    pub(crate) fn discard(
        &self,
        changed: &[String],
        new: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        if !changed.is_empty() {
            let mut command = self.command();
            command.args(["--literal-pathspecs", "restore", "--worktree"]);
            command.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
            let names = changed.join("\0").into_bytes();
            self.launch(&mut command, Some(names), cancelled)?;
        }
        for paths in new.chunks(NAMES_AT_ONCE) {
            let mut command = self.command();
            command.args(["--literal-pathspecs", "clean", "--force", "--quiet", "--"]);
            self.launch(command.args(paths), None, cancelled)?;
        }
        Ok(())
    }

    /// Writes a file without the lines to discard.
    pub(crate) fn discard_lines(
        &self,
        path: &str,
        content: &WithoutLines,
    ) -> Result<(), GitFailure> {
        let place = self.root.join(path);
        if std::fs::read(&place).map_err(unusable)? != content.before {
            return Err(GitProblem::WrittenMeanwhile.into());
        }
        let beside = beside(&place)?;
        let write = || {
            std::fs::write(&beside, &content.after)?;
            std::fs::set_permissions(&beside, std::fs::metadata(&place)?.permissions())?;
            std::fs::rename(&beside, &place)
        };
        write().map_err(|err| {
            let _ = std::fs::remove_file(&beside);
            unusable(err)
        })
    }

    /// Brings back what was discarded, in every file or in none: what was changed since stays.
    pub(crate) fn bring_back(
        &self,
        files: &[Discarded],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let now = self.contents(&paths, false, cancelled)?;
        let (mut back, mut changed) = (Vec::new(), Vec::new());
        for (file, now) in files.iter().zip(now) {
            let content = if now == file.before {
                continue;
            } else if self.file_above(&file.path).is_some() {
                None
            } else if now == file.after {
                Some(file.before.clone())
            } else {
                self.both(file, &now, cancelled)?
            };
            match content {
                Some(content) => back.push((&file.path, content)),
                None => changed.push(file.path.clone()),
            }
        }
        if !changed.is_empty() {
            return Err(GitProblem::DiscardedSince(changed).into());
        }
        for (path, content) in back {
            self.write_content(path, &content)?;
        }
        Ok(())
    }

    /// The file with what was discarded and what was changed since; nothing when both are about the
    /// same lines.
    fn both(
        &self,
        file: &Discarded,
        now: &Content,
        cancelled: &AtomicBool,
    ) -> Result<Option<Content>, GitFailure> {
        let (Content::File { .. }, Content::File { .. }) = (&file.before, &file.after) else {
            return Ok(None);
        };
        let Content::File { is_executable, .. } = now else {
            return Ok(None);
        };
        let folder = Scratch::new(self)?;
        let sides = [(&file.after, "after"), (&file.before, "before")];
        for (content, name) in sides {
            self.write_object(content.id().unwrap_or_default(), &folder.0.join(name))?;
        }
        let merged = folder.0.join("merged");
        std::fs::copy(self.root.join(&file.path), &merged).map_err(unusable)?;
        let mut command = self.command();
        command.args(["merge-file", "--quiet"]);
        command.args([&merged, &folder.0.join("after"), &folder.0.join("before")]);
        // Fails for lines in conflict, and for a file that is not text.
        if !command.status().map_err(unusable)?.success() {
            return Ok(None);
        }
        let id = self.copy_in(&merged, cancelled)?;
        Ok(Some(Content::File {
            id,
            is_executable: *is_executable,
        }))
    }

    /// What is at each of these paths, written in the objects of git when `keep` is set.
    fn contents(
        &self,
        paths: &[String],
        keep: bool,
        cancelled: &AtomicBool,
    ) -> Result<Vec<Content>, GitFailure> {
        let mut contents = Vec::new();
        let mut batch: Vec<(usize, &str)> = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            let place = self.root.join(path);
            let content = match place.symlink_metadata() {
                Err(err) if is_nothing(&err) => Content::Nothing,
                Err(err) => return Err(unusable(err)),
                Ok(found) if found.is_symlink() => {
                    let target = std::fs::read_link(&place).map_err(unusable)?;
                    let target = target.to_string_lossy().into_owned().into_bytes();
                    let id = self.hash(None, keep, Some(target), cancelled)?;
                    Content::Link { id }
                }
                Ok(found) if found.is_file() => {
                    // Git reads a list of names line by line, and `"` starts a quoted one.
                    let id = match path.contains('\n') || path.starts_with('"') {
                        true => self.hash(Some(&place), keep, None, cancelled)?,
                        false => {
                            batch.push((i, path));
                            String::new()
                        }
                    };
                    let is_executable = host::is_executable(&found);
                    Content::File { id, is_executable }
                }
                Ok(_) => Content::Other,
            };
            contents.push(content);
        }
        if batch.is_empty() {
            return Ok(contents);
        }
        let names: Vec<&str> = batch.iter().map(|(_, path)| *path).collect();
        let mut args = vec!["hash-object", "--no-filters", "--stdin-paths"];
        args.extend(keep.then_some("-w"));
        let mut command = self.command();
        let names = Some(format!("{}\n", names.join("\n")).into_bytes());
        let [_, said] = self.launch_output(command.args(args), names, cancelled, true)?;
        for ((i, _), found) in batch.into_iter().zip(said.lines()) {
            if let Content::File { id, .. } = &mut contents[i] {
                *id = found.to_owned();
            }
        }
        Ok(contents)
    }

    fn copy_in(&self, file: &Path, cancelled: &AtomicBool) -> Result<String, GitFailure> {
        self.hash(Some(file), true, None, cancelled)
    }

    /// The id of one file, or of these bytes.
    fn hash(
        &self,
        file: Option<&Path>,
        keep: bool,
        bytes: Option<Vec<u8>>,
        cancelled: &AtomicBool,
    ) -> Result<String, GitFailure> {
        let mut command = self.command();
        command.args(["hash-object", "--no-filters"]);
        command.args(keep.then_some("-w"));
        match file {
            Some(file) => command.arg("--").arg(file),
            None => command.arg("--stdin"),
        };
        let [_, said] = self.launch_output(&mut command, bytes, cancelled, true)?;
        Ok(said.trim().to_owned())
    }

    /// Puts a content at a path, beside it first: the file is never half written.
    fn write_content(&self, path: &str, content: &Content) -> Result<(), GitFailure> {
        let place = self.root.join(path);
        let folder = place.parent().unwrap_or(&self.root);
        let beside = beside(&place)?;
        let written = match content {
            Content::Nothing => return std::fs::remove_file(&place).map_err(unusable),
            Content::Other => return Ok(()),
            Content::Link { id } => std::fs::create_dir_all(folder)
                .map_err(unusable)
                .and_then(|()| self.object(id))
                .and_then(|target| {
                    let target = String::from_utf8_lossy(&target).into_owned();
                    host::make_link(Path::new(&target), &beside).map_err(unusable)
                }),
            Content::File { id, is_executable } => std::fs::create_dir_all(folder)
                .map_err(unusable)
                .and_then(|()| self.write_object(id, &beside))
                .and_then(|()| {
                    // The rights of the file that is there, when there is one.
                    if let Ok(found) = std::fs::metadata(&place) {
                        std::fs::set_permissions(&beside, found.permissions()).map_err(unusable)?;
                    }
                    host::set_executable(&beside, *is_executable).map_err(unusable)
                }),
        };
        let written = written.and_then(|()| std::fs::rename(&beside, &place).map_err(unusable));
        if written.is_err() {
            let _ = std::fs::remove_file(&beside);
        }
        written
    }

    /// Writes the bytes of an object in a file, whatever its size.
    fn write_object(&self, id: &str, file: &Path) -> Result<(), GitFailure> {
        let out = File::create_new(file).map_err(unusable)?;
        let mut command = self.command();
        command.args(["cat-file", "blob", id]).stdout(out);
        let said = command.stderr(Stdio::piped()).output().map_err(unusable)?;
        match said.status.success() {
            true => Ok(()),
            false => Err(GitFailure {
                message: String::from_utf8_lossy(&said.stderr).trim().to_owned(),
                ..Default::default()
            }),
        }
    }

    fn object(&self, id: &str) -> Result<Vec<u8>, GitFailure> {
        let mut command = self.command();
        let said = command.args(["cat-file", "blob", id]).output();
        Ok(said.map_err(unusable)?.stdout)
    }

    /// What was discarded from these files, as a patch to read.
    pub fn show_discarded(&self, files: &[Discarded]) -> Vec<(String, String)> {
        let parts = files.iter().map(|file| {
            let object = |content: &Content| match content.id() {
                Some(id) => id.to_owned(),
                None => self
                    .output(&["hash-object", "-w", "--stdin"], Some(Vec::new()))
                    .map(|id| id.trim().to_owned())
                    .unwrap_or_default(),
            };
            let (after, before) = (object(&file.after), object(&file.before));
            let mut command = self.command();
            command.args(["diff", "--no-ext-diff", "--no-textconv", "--no-color"]);
            command.args([&after, &before]);
            let said = command.output().map(|said| said.stdout).unwrap_or_default();
            let said = String::from_utf8_lossy(&said).into_owned();
            // The names of objects mean nothing to the user.
            let lines = said.lines().skip_while(|line| !line.starts_with("@@"));
            let lines: Vec<&str> = lines.collect();
            (file.path.clone(), lines.join("\n"))
        });
        parts.collect()
    }
}

/// Where to write a file before it takes its place: it is never half written.
fn beside(place: &Path) -> Result<PathBuf, GitFailure> {
    Ok(place.with_file_name(random_name(".fluxio-back")?))
}

/// A folder of the repository, out of its files, that goes away with this.
struct Scratch(PathBuf);

impl Scratch {
    fn new(git: &Git) -> Result<Self, GitFailure> {
        let name = random_name("fluxio-back")?;
        let args = ["rev-parse", "--git-path", &name];
        let folder = git.read(&args).unwrap_or(name.clone());
        let folder = git.root.join(folder);
        host::make_private_folder(&folder).map_err(unusable)?;
        Ok(Self(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn random_name(start: &str) -> Result<String, GitFailure> {
    let mut name = [0; 16];
    getrandom::fill(&mut name).map_err(|err| unusable(std::io::Error::other(err)))?;
    Ok(format!("{start}-{:032x}", u128::from_ne_bytes(name)))
}

/// Whether nothing is at a path: a folder of it may be missing, or be a file.
fn is_nothing(err: &std::io::Error) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    matches!(err.kind(), NotFound | NotADirectory)
}

fn unusable(err: std::io::Error) -> GitFailure {
    GitFailure {
        message: err.to_string(),
        ..Default::default()
    }
}
