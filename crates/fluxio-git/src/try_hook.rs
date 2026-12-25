//! Runs a hook as git would, without the commit or the push.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::actions::{GitFailure, GitProblem};
use crate::hook_run::{HookWatch, private_folder};
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;

/// The first git that can run a hook alone.
pub const SINCE: (u32, u32) = (2, 36);

/// A hook to try, in the folder of its repository.
#[derive(Clone, Debug)]
pub struct Trial {
    pub git: PathBuf,
    pub root: PathBuf,
    pub name: String,
}

impl Trial {
    /// Ends once the hook has. The files it changes stay changed.
    pub fn run(&self, env: &TerminalEnv, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let folder = private_folder();
        let args = self.args(env, folder.as_deref());
        let mut command = process::git(&self.git, env, &self.root);
        command.args(["hook", "run", &self.name, "--"]).args(args);
        let result =
            process::run_whole(&mut command, env, None, cancelled, false, Stop::Ask, |_| {});
        if let Some(folder) = folder {
            let _ = std::fs::remove_dir_all(folder);
        }
        result.map(drop).map_err(|failure| {
            let hook = env.hooks.as_ref().and_then(HookWatch::refusal);
            GitFailure {
                problem: hook
                    .map(|hook| GitProblem::Hook(Box::new(hook)))
                    .or(failure.problem),
                ..failure
            }
        })
    }

    /// What git gives to a hook of this name, about the last commit.
    fn args(&self, env: &TerminalEnv, folder: Option<&Path>) -> Vec<String> {
        let read = |args: &[&str]| {
            let mut command = process::git(&self.git, env, &self.root);
            let said = command.args(args).output().ok()?;
            let said = said.status.success().then_some(said.stdout)?;
            Some(String::from_utf8_lossy(&said).trim_end().to_owned())
        };
        let message = || {
            let said = read(&["log", "-1", "--format=%B"]).unwrap_or_default();
            // A copy: the hook may change it.
            let file = folder.map(|folder| folder.join("message"));
            let written = file.filter(|file| std::fs::write(file, said + "\n").is_ok());
            written.map(|file| file.to_string_lossy().into_owned())
        };
        let head = || read(&["rev-parse", "HEAD"]).unwrap_or_default();
        match self.name.as_str() {
            "commit-msg" | "applypatch-msg" => message().into_iter().collect(),
            "prepare-commit-msg" => message().into_iter().chain(["message".into()]).collect(),
            "pre-push" => {
                let remotes = read(&["remote"]).unwrap_or_default();
                let remote = remotes.lines().find(|name| *name == "origin");
                let remote = remote.or(remotes.lines().next()).unwrap_or("origin");
                let address = read(&["remote", "get-url", "--push", remote]);
                vec![remote.to_owned(), address.unwrap_or_default()]
            }
            "pre-rebase" => vec!["HEAD".into()],
            "post-checkout" => vec![head(), head(), "1".into()],
            "post-merge" => vec!["0".into()],
            "post-rewrite" => vec!["amend".into()],
            _ => Vec::new(),
        }
    }
}
