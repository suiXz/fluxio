//! Shows a diff or a conflict in another application, started by git, which knows how each one is
//! told what to open.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use fluxio_core::{ChangeArea, DiffSource};

use crate::actions::{Git, GitAction, GitFailure, GitProblem};
use crate::identity::UserConfig;
use crate::partial_stash::copy_index;
use crate::patch::Scratch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Diff,
    Merge,
}

/// The tools that the settings of git name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamedTools {
    pub diff: Option<String>,
    pub merge: Option<String>,
}

/// An application that git can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// The name git gives it.
    pub key: String,
    /// Where it is; git looks for it, or asks its settings, without that.
    pub program: Option<PathBuf>,
}

/// How a file is once the application is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// Without any mark of a conflict: it is staged.
    Resolved,
    /// Written, with conflicts left.
    StillMarked,
    Unchanged,
    /// The conflict was ended elsewhere while the application was open.
    Elsewhere,
}

/// Tools that only live in a terminal: nobody would see them.
const IN_TERMINAL: [&str; 3] = ["vimdiff", "nvimdiff", "emerge"];

impl UserConfig {
    /// The tools that git is set to use, but for those that need a terminal.
    pub fn tools(&self) -> NamedTools {
        let mut command = self.command(Path::new("/"));
        command.args([
            "config",
            "-z",
            "--get-regexp",
            r"^(diff|merge)\.(gui)?tool$",
        ]);
        let said = command.output().map(|said| said.stdout).unwrap_or_default();
        let said = String::from_utf8_lossy(&said).into_owned();
        let settings: Vec<_> = said
            .split('\0')
            .filter_map(|setting| setting.split_once('\n'))
            .collect();
        let first = |keys: &[&str]| {
            let named = keys.iter().filter_map(|key| {
                // The last one written wins.
                let mut settings = settings.iter().rev();
                settings.find(|(name, _)| name == key).map(|(_, tool)| tool)
            });
            // `vimdiff2` and the like are the same one, laid out in another way.
            let shown =
                |tool: &&&str| !tool.is_empty() && !IN_TERMINAL.iter().any(|t| tool.starts_with(t));
            named.into_iter().find(shown).map(|tool| (*tool).to_owned())
        };
        NamedTools {
            diff: first(&["diff.guitool", "merge.guitool", "diff.tool", "merge.tool"]),
            merge: first(&["merge.guitool", "merge.tool"]),
        }
    }
}

/// Whether a text still has the marks that git leaves around a conflict.
pub fn has_conflict_marks(text: &[u8]) -> bool {
    text.split(|byte| *byte == b'\n')
        .any(|line| line.starts_with(b"<<<<<<<"))
}

impl Tool {
    /// The start of a command where git finds the application.
    fn command(&self, git: &Git) -> Command {
        let mut command = git.command();
        if let Some(program) = &self.program {
            for kind in ["difftool", "mergetool"] {
                let mut setting = std::ffi::OsString::from(format!("{kind}.{}.path=", self.key));
                setting.push(program);
                command.arg("-c").arg(setting);
            }
        }
        command
    }
}

impl Git {
    /// Shows how a file differs in `tool`, and waits until it is closed. `paths` has both names of
    /// a renamed file.
    pub fn open_diff(
        &self,
        tool: &Tool,
        source: &DiffSource,
        paths: &[String],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let scratch = Scratch::new()?;
        let mut command = tool.command(self);
        command.args(["--literal-pathspecs", "difftool", "--no-prompt", "-M"]);
        command.arg(format!("--tool={}", tool.key));
        match source {
            DiffSource::Commit(id) => {
                command.args(self.sides_of(id.as_str(), paths));
            }
            DiffSource::Between(base, target) => {
                command.args([base.as_str(), target.as_str()]);
            }
            DiffSource::Working(ChangeArea::Staged) => {
                command.arg("--cached");
            }
            DiffSource::Working(ChangeArea::Unstaged) => {
                let index = self.index_with_new_files(&scratch, cancelled)?;
                command.env("GIT_INDEX_FILE", index);
            }
            DiffSource::Now { from, backwards } => {
                let index = self.index_with_new_files(&scratch, cancelled)?;
                command.env("GIT_INDEX_FILE", index);
                command.args(backwards.then_some("-R")).arg(from.as_str());
            }
        }
        command.arg("--").args(paths);
        self.launch_output(&mut command, None, cancelled, false)
            .map(drop)
    }

    /// The two trees between which a commit changes a file; a stash keeps its new files apart.
    fn sides_of(&self, commit: &str, paths: &[String]) -> [String; 2] {
        let parents = self.read(&["rev-list", "--parents", "-n1", commit, "--"]);
        let parents = parents.unwrap_or_default();
        let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
        if let ([_, _, new], [path, ..]) = (parents.as_slice(), paths) {
            let has = |tree: &str| {
                let file = format!("{tree}:{path}");
                self.read(&["rev-parse", "--verify", "--quiet", &file])
                    .is_some()
            };
            if has(new) && !has(commit) {
                return [self.empty_tree(), (*new).to_owned()];
            }
        }
        let base = parents.first().map(|id| (*id).to_owned());
        [base.unwrap_or_else(|| self.empty_tree()), commit.to_owned()]
    }

    /// Opens a file in conflict in `tool`, waits until it is closed, then judges by the file: git
    /// would stage it whatever is left in it, so it is given an index of its own.
    pub fn open_merge(
        &self,
        tool: &Tool,
        path: &str,
        cancelled: &AtomicBool,
    ) -> Result<Closed, GitFailure> {
        let sides = self.sides_in_conflict(path);
        // Git would ask which side to keep, when one has no file or something else than a file.
        let both = ["2", "3"].iter().all(|side| {
            let mut sides = sides.iter();
            sides.any(|(mode, stage)| stage == side && mode.starts_with("100"))
        });
        if !both {
            return Err(GitProblem::NotForMergeTool.into());
        }
        let scratch = Scratch::new()?;
        let index = self.read(&["rev-parse", "--git-path", "index"]);
        let index = self.root.join(index.unwrap_or_default());
        let copy = scratch.path("index");
        copy_index(&index, &copy).map_err(crate::discard::unusable)?;
        let file = self.root.join(path);
        let before = std::fs::read(&file).ok();
        let mut command = tool.command(self);
        command.env("GIT_INDEX_FILE", copy).args([
            "-c",
            "mergetool.keepBackup=false",
            "-c",
            "mergetool.writeToTemp=true",
            "--literal-pathspecs",
            "mergetool",
            "--no-prompt",
        ]);
        command.arg(format!("--tool={}", tool.key));
        command.args(["--", path]);
        let ended = self.launch_output(&mut command, None, cancelled, false);
        if self.sides_in_conflict(path) != sides {
            return Ok(Closed::Elsewhere);
        }
        let after = std::fs::read(&file).ok();
        if before == after {
            // Git also fails when nothing was written, as it cannot ask what to think of it.
            return match ended {
                Err(failure) if failure.message.contains("is not available as") => Err(failure),
                _ => Ok(Closed::Unchanged),
            };
        }
        if after.as_deref().is_none_or(has_conflict_marks) {
            return Ok(Closed::StillMarked);
        }
        let stage = GitAction::Stage {
            paths: vec![path.to_owned()],
        };
        self.run_until(&stage, cancelled).map(|()| Closed::Resolved)
    }

    /// The kind and the number of each version that git keeps of a file in conflict.
    fn sides_in_conflict(&self, path: &str) -> Vec<(String, String)> {
        let list = ["--literal-pathspecs", "ls-files", "-u", "-z", "--", path];
        let said = self.read(&list).unwrap_or_default();
        let sides = said.split('\0').filter_map(|line| {
            let mut words = line.split_whitespace();
            let (mode, _, stage) = (words.next()?, words.next()?, words.next()?);
            Some((mode.to_owned(), stage.to_owned()))
        });
        sides.collect()
    }
}
