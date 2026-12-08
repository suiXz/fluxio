//! Acts on a repository with the user's own git, as a command typed in a terminal would.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use fluxio_core::CommitId;

use crate::programs::TerminalEnv;

const CHECK_EVERY: Duration = Duration::from_millis(20);
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Variables that would send git to another repository than the one on screen.
const FOREIGN: [&str; 4] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAction {
    /// Checks out a local branch.
    Switch {
        branch: String,
    },
    /// Creates a local branch that follows a remote one, and checks it out.
    Track {
        branch: String,
        remote_ref: String,
    },
    /// Creates a branch on a commit, and checks it out if asked.
    Create {
        branch: String,
        at: CommitId,
        switch: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    /// Git refuses when the branch is not merged.
    Delete {
        branch: String,
    },
    /// Reads every remote again; the local branches and the files do not change.
    Fetch,
    /// Puts files in the index as they are on disk, deleted ones included.
    Stage {
        paths: Vec<String>,
    },
    /// Puts files back in the index as they are in HEAD; the disk does not change.
    Unstage {
        paths: Vec<String>,
    },
    /// Puts files on disk back as they are in the index: their unstaged changes are lost.
    Restore {
        paths: Vec<String>,
    },
    /// Deletes new files; git leaves the ones it already follows, and the ignored ones.
    Clean {
        paths: Vec<String>,
    },
    /// Applies a patch to the index alone; git refuses one that does not match.
    Patch {
        patch: Vec<u8>,
        reverse: bool,
    },
    /// Commits the index.
    Commit {
        message: String,
    },
    /// Replaces the last commit, which must still be `head`, by one with the index and this message.
    Amend {
        message: String,
        head: CommitId,
    },
    /// Puts every uncommitted file aside, new ones included; ignored files stay.
    StashPush {
        message: String,
    },
    /// Brings the files of a stash back; the stash stays.
    StashApply {
        stash: CommitId,
    },
    /// Brings the files of a stash back, then drops it unless there is a conflict.
    StashPop {
        stash: CommitId,
    },
    /// Deletes a stash.
    StashDrop {
        stash: CommitId,
    },
}

impl GitAction {
    fn names(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Create { branch, .. }
            | GitAction::Delete { branch } => vec![branch],
            GitAction::Track { branch, remote_ref } => vec![branch, remote_ref],
            GitAction::Rename { from, to } => vec![from, to],
            _ => Vec::new(),
        }
    }

    /// Whether the action only changes the index.
    pub fn is_index_only(&self) -> bool {
        matches!(
            self,
            GitAction::Stage { .. } | GitAction::Unstage { .. } | GitAction::Patch { .. }
        )
    }

    /// What git reads on its input: names and messages of any length, never read as options.
    fn input(&self) -> Option<Vec<u8>> {
        match self {
            GitAction::Stage { paths }
            | GitAction::Unstage { paths }
            | GitAction::Restore { paths } => Some(paths.join("\0").into_bytes()),
            GitAction::Commit { message } | GitAction::Amend { message, .. } => {
                Some(message.clone().into_bytes())
            }
            GitAction::Patch { patch, .. } => Some(patch.clone()),
            _ => None,
        }
    }

    /// Branch on which the repository is after the action, when it changes it.
    pub fn checks_out(&self) -> Option<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Track { branch, .. }
            | GitAction::Create {
                branch,
                switch: true,
                ..
            } => Some(branch),
            _ => None,
        }
    }

    /// Stash the action is about: git renumbers them, only their commit tells them apart.
    fn stash(&self) -> Option<&CommitId> {
        match self {
            GitAction::StashApply { stash }
            | GitAction::StashPop { stash }
            | GitAction::StashDrop { stash } => Some(stash),
            _ => None,
        }
    }

    /// Whether the action may leave conflicts in the files.
    pub fn may_conflict(&self) -> bool {
        matches!(
            self,
            GitAction::StashApply { .. } | GitAction::StashPop { .. }
        )
    }

    fn args(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch } => vec!["switch", "--no-guess", branch],
            GitAction::Track { branch, remote_ref } => {
                vec!["switch", "--create", branch, "--track", remote_ref]
            }
            GitAction::Create {
                branch,
                at,
                switch: true,
            } => vec!["switch", "--no-track", "--create", branch, at.as_str()],
            GitAction::Create { branch, at, .. } => {
                vec!["branch", "--no-track", branch, at.as_str()]
            }
            GitAction::Rename { from, to } => vec!["branch", "--move", from, to],
            GitAction::Delete { branch } => vec!["branch", "--delete", branch],
            GitAction::Fetch => vec!["fetch", "--all"],
            GitAction::Stage { .. } => vec![
                "--literal-pathspecs",
                "add",
                "--all",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Unstage { .. } => vec![
                "--literal-pathspecs",
                "reset",
                "--quiet",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Restore { .. } => vec![
                "--literal-pathspecs",
                "restore",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Clean { paths } => {
                let mut args = vec!["--literal-pathspecs", "clean", "--force", "--quiet", "--"];
                args.extend(paths.iter().map(String::as_str));
                args
            }
            GitAction::Patch { reverse, .. } => {
                // Exactly these lines, whatever the user's settings on spaces.
                let mut args = vec!["-c", "apply.ignoreWhitespace=no", "apply", "--cached"];
                args.push("--whitespace=nowarn");
                args.extend(reverse.then_some("--reverse"));
                args
            }
            GitAction::Commit { .. } => vec!["commit", "--file=-"],
            GitAction::Amend { .. } => vec!["commit", "--amend", "--file=-"],
            GitAction::StashPush { message } if message.is_empty() => {
                vec!["stash", "push", "--include-untracked"]
            }
            GitAction::StashPush { message } => {
                vec!["stash", "push", "--include-untracked", "--message", message]
            }
            // Followed by the current number of the stash.
            GitAction::StashApply { .. } => vec!["stash", "apply"],
            GitAction::StashPop { .. } => vec!["stash", "pop"],
            GitAction::StashDrop { .. } => vec!["stash", "drop"],
        }
    }
}

/// A problem seen by Fluxio itself, for the interface to say in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitProblem {
    InvalidName(String),
    /// The commit to amend is not the last one any more.
    HeadMoved,
    StashGone,
    /// The program, and why it does not run.
    CannotRun(String, String),
}

impl From<GitProblem> for GitFailure {
    fn from(problem: GitProblem) -> Self {
        Self {
            message: format!("{problem:?}"),
            problem: Some(problem),
            ..Default::default()
        }
    }
}

/// What went wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFailure {
    /// What git says.
    pub message: String,
    /// Files it names, such as the ones a checkout would overwrite.
    pub files: Vec<String>,
    /// The action was done all the same: a hook failed after a checkout, or files are in conflict.
    pub done: bool,
    /// Set when git is not the one that refused.
    pub problem: Option<GitProblem>,
}

/// The user's git, in one repository.
#[derive(Clone, Debug)]
pub struct Git {
    pub program: PathBuf,
    pub env: TerminalEnv,
    pub root: PathBuf,
}

impl Git {
    pub fn run(&self, action: &GitAction) -> Result<(), GitFailure> {
        self.run_until(action, &AtomicBool::new(false))
    }

    /// Stops git as soon as `cancelled` is set; the failure is then empty.
    pub fn run_until(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        // A repository can hold any name: one like an option must not reach git.
        if let Some(name) = action.names().iter().find(|name| !is_branch_name(name)) {
            return Err(GitProblem::InvalidName(name.to_string()).into());
        }
        if matches!(action, GitAction::Stage { paths } | GitAction::Unstage { paths } | GitAction::Restore { paths } | GitAction::Clean { paths } if paths.is_empty())
        {
            return Ok(());
        }
        if let GitAction::Amend { head, .. } = action
            && self.read(&["rev-parse", "HEAD"]).as_deref() != Some(head.as_str())
        {
            return Err(GitProblem::HeadMoved.into());
        }
        let unusable = |err: std::io::Error| {
            let program = self.program.display().to_string();
            GitFailure::from(GitProblem::CannotRun(program, err.to_string()))
        };
        let mut command = self.command();
        command.args(action.args());
        if let Some(stash) = action.stash() {
            let Some(number) = self.stash_number(stash) else {
                return Err(GitProblem::StashGone.into());
            };
            command.arg(format!("stash@{{{number}}}"));
        }
        let conflicts_before = action.may_conflict() && !self.conflicts().is_empty();
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let input = action.input();
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().map_err(unusable)?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            // Written apart: git may answer before it has read everything.
            std::thread::spawn(move || stdin.write_all(&input));
        }
        // Read apart: git would wait for ever once a pipe nobody reads is full.
        let said = [read(child.stderr.take()), read(child.stdout.take())];
        let status = loop {
            if cancelled.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitFailure::default());
            }
            match child.try_wait().map_err(unusable)? {
                Some(status) => break status,
                None => std::thread::sleep(CHECK_EVERY),
            }
        };
        if status.success() {
            return Ok(());
        }
        // A program started by a hook may keep the pipe open after git has ended.
        let said = said.map(|text| text.recv_timeout(LAST_WORDS).unwrap_or_default());
        let mut failure = failure(&said);
        if let Some(branch) = action.checks_out() {
            failure.done = self.is_on(branch);
            if failure.done {
                failure.files.clear();
            }
        } else if action.may_conflict() {
            let conflicts = self.conflicts();
            if !conflicts_before && !conflicts.is_empty() {
                failure.done = true;
                failure.files = conflicts;
            }
        } else {
            failure.files.clear();
        }
        Err(failure)
    }

    fn is_on(&self, branch: &str) -> bool {
        self.read(&["symbolic-ref", "HEAD"]) == Some(format!("refs/heads/{branch}"))
    }

    fn stash_number(&self, stash: &CommitId) -> Option<usize> {
        let list = self.read(&["stash", "list", "--format=%H"])?;
        list.lines().position(|id| id == stash.as_str())
    }

    /// Files a merge left for the user to resolve.
    fn conflicts(&self) -> Vec<String> {
        let args = ["diff", "--name-only", "--diff-filter=U", "-z"];
        let files = self.read(&args).unwrap_or_default();
        let files = files.split('\0').filter(|file| !file.is_empty());
        files.map(str::to_owned).collect()
    }

    /// What a command that changes nothing prints.
    fn read(&self, args: &[&str]) -> Option<String> {
        let output = self.command().args(args).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        output.status.success().then_some(text)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .current_dir(&self.root)
            .stdin(Stdio::null())
            // Nobody could answer a question asked in a terminal.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", ":");
        for name in FOREIGN {
            command.env_remove(name);
        }
        let values = [
            ("PATH", &self.env.path),
            ("SSH_AUTH_SOCK", &self.env.ssh_agent),
        ];
        for (name, value) in values {
            if let Some(value) = value {
                command.env(name, value);
            }
        }
        command
    }
}

fn read(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut said = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut said);
        }
        let _ = sender.send(String::from_utf8_lossy(&said).into_owned());
    });
    receiver
}

/// Reads what git wrote: its errors, then its normal output.
fn failure(said: &[String; 2]) -> GitFailure {
    let errors = without_colors(&said[0]);
    let said = said.iter().map(|text| without_colors(text));
    let said = said.map(|text| text.trim_end().to_owned());
    let message = said
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    // Whatever its language, git writes each file on its own line, after a tab. Its normal output
    // may hold a whole `git status`.
    let files = errors
        .lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|file| file.trim().to_owned())
        .collect();
    GitFailure {
        message,
        files,
        ..Default::default()
    }
}

/// Drops the color codes a hook may print.
fn without_colors(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        plain.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    plain
}

/// Whether git accepts this name for a branch.
pub fn is_branch_name(name: &str) -> bool {
    let valid = gix::validate::reference::name_partial(name.into()).is_ok();
    valid && !name.starts_with('-') && name != "HEAD"
}
