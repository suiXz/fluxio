//! Acts on a repository with the user's own git, as a command typed in a terminal would.

use std::io::Read;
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
}

impl GitAction {
    fn names(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Create { branch, .. }
            | GitAction::Delete { branch } => vec![branch],
            GitAction::Track { branch, remote_ref } => vec![branch, remote_ref],
            GitAction::Rename { from, to } => vec![from, to],
            GitAction::Fetch => Vec::new(),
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
    /// The branch was checked out all the same: a hook failed after it.
    pub done: bool,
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
            return Err(GitFailure {
                message: format!("invalid branch name: {name}"),
                ..Default::default()
            });
        }
        let unusable = |err: std::io::Error| GitFailure {
            message: format!("{}: {err}", self.program.display()),
            ..Default::default()
        };
        let mut command = self.command();
        command.args(action.args());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(unusable)?;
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
        match action.checks_out() {
            Some(branch) => failure.done = self.is_on(branch),
            None => failure.files.clear(),
        }
        Err(failure)
    }

    fn is_on(&self, branch: &str) -> bool {
        let output = self.command().args(["symbolic-ref", "HEAD"]).output();
        output.is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout).trim() == format!("refs/heads/{branch}")
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .current_dir(&self.root)
            .stdin(Stdio::null())
            // Nobody could answer a question asked in a terminal.
            .env("GIT_TERMINAL_PROMPT", "0");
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

fn failure(said: &[String]) -> GitFailure {
    let said = said.iter().map(|text| text.trim_end());
    let message = said
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    // Whatever its language, git writes each file on its own line, after a tab.
    let files = message
        .lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|file| file.trim().to_owned())
        .collect();
    GitFailure {
        message,
        files,
        done: false,
    }
}

/// Whether git accepts this name for a branch.
pub fn is_branch_name(name: &str) -> bool {
    let valid = gix::validate::reference::name_partial(name.into()).is_ok();
    valid && !name.starts_with('-') && name != "HEAD"
}
