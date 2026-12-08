//! Acts on a repository with the user's own git, as a command typed in a terminal would.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use fluxio_core::CommitId;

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
}

impl GitAction {
    fn names(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Create { branch, .. }
            | GitAction::Delete { branch } => vec![branch],
            GitAction::Track { branch, remote_ref } => vec![branch, remote_ref],
            GitAction::Rename { from, to } => vec![from, to],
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
    /// Where git and its hooks look for programs; the one of Fluxio when not given.
    pub search_path: Option<OsString>,
    pub root: PathBuf,
}

impl Git {
    pub fn run(&self, action: &GitAction) -> Result<(), GitFailure> {
        // A repository can hold any name: one like an option must not reach git.
        if let Some(name) = action.names().iter().find(|name| !is_branch_name(name)) {
            return Err(GitFailure {
                message: format!("invalid branch name: {name}"),
                ..Default::default()
            });
        }
        let output = self.command().args(action.args()).output();
        let output = output.map_err(|err| GitFailure {
            message: format!("{}: {err}", self.program.display()),
            ..Default::default()
        })?;
        if output.status.success() {
            return Ok(());
        }
        let said =
            [output.stderr, output.stdout].map(|out| String::from_utf8_lossy(&out).into_owned());
        let mut failure = failure(&said);
        failure.done = action.checks_out().is_some_and(|branch| self.is_on(branch));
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
        if let Some(path) = &self.search_path {
            command.env("PATH", path);
        }
        command
    }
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
