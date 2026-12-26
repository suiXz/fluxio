//! Gets or sends again the large files that git went on without.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::{Git, GitAction, GitFailure, GitProblem};
use crate::host;
use crate::large_files::says_missing;
use crate::programs::Lfs;

/// What the hook of the user gets at its start: Git LFS reads the refs that git sends, then the
/// rest of the hook does.
const CALL: &str = r#"
# Sends the files kept by Git LFS.
lfs_refs=$(cat)
printf '%s\n' "$lfs_refs" | git lfs pre-push "$@" || exit 1
if [ -n "$lfs_refs" ]; then
exec <<EOF
$lfs_refs
EOF
fi
"#;
const SHELLS: [&str; 5] = ["sh", "bash", "dash", "zsh", "ksh"];
/// How many ids a command gets: its length has a limit.
const AT_ONCE: usize = 200;
const PRE_PUSH: &str = "pre-push";

impl Git {
    pub(super) fn pull_large_files(&self, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let args = GitAction::PullLargeFiles.args();
        let result = self.launch(self.command().args(args), None, cancelled);
        result.map_err(|mut failure| {
            let list = self.read(&["lfs", "ls-files", "--long"]);
            let files = missing_files(&failure.message, &list.unwrap_or_default());
            if !files.is_empty() {
                failure.problem = Some(GitProblem::LargeFilesLeftOut {
                    files,
                    missing: true,
                });
            }
            failure
        })
    }

    /// Git LFS writes what a pointer stands for, once it has got it and kept it.
    pub(super) fn download_large_file(
        &self,
        path: &str,
        pointers: &[Vec<u8>],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        for pointer in pointers {
            let mut command = self.command();
            command.args(["lfs", "smudge", "--", path]);
            let result = self.launch(&mut command, Some(pointer.clone()), cancelled);
            result.map_err(|mut failure| {
                if says_missing(&failure.message) {
                    failure.problem = Some(GitProblem::LargeFilesLeftOut {
                        files: vec![path.to_owned()],
                        missing: true,
                    });
                }
                failure
            })?;
        }
        Ok(())
    }

    /// The large files that a push of `branch` is about to leave here: Git LFS adds its hook by
    /// itself, but not over the one of the user, and says nothing of it.
    pub(super) fn large_files_forgotten(&self, branch: &str, remote: &str) -> Option<GitProblem> {
        self.env.left_out.as_ref()?;
        let hook = self.push_hook()?;
        if calls_lfs(&std::fs::read_to_string(&hook).ok()?) {
            return None;
        }
        let list = self.read(&["lfs", "push", "--dry-run", remote, branch])?;
        let files: Vec<_> = to_send(&list).collect();
        (!files.is_empty()).then(|| GitProblem::LargeFilesNotSent {
            remote: remote.to_owned(),
            files,
            can_add: self.can_change(&hook),
        })
    }

    /// Sends what the hook of a push, passed over, would have sent: git says nothing of it.
    pub(super) fn send_like_hook(
        &self,
        branch: &str,
        remote: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let hook = self
            .push_hook()
            .and_then(|hook| std::fs::read_to_string(hook).ok());
        if self.env.lfs == Lfs::Missing || !hook.is_some_and(|hook| calls_lfs(&hook)) {
            return Ok(());
        }
        let args = ["lfs", "push", remote, branch];
        self.launch(self.command().args(args), None, cancelled)
    }

    /// Keeps what the push left here, unless its hook called Git LFS in a way of its own.
    pub(super) fn tell_not_sent(&self, forgotten: Option<GitProblem>) {
        let progress = self.env.lfs_progress.as_ref();
        let sent = progress.and_then(|file| std::fs::read_to_string(file).ok());
        let is_sent = sent.is_some_and(|lines| lines.starts_with("upload "));
        if let (Some(problem), Some(left_out)) = (forgotten, &self.env.left_out)
            && !is_sent
        {
            left_out.not_sent(problem);
        }
    }

    pub(super) fn send_large_files(
        &self,
        remote: &str,
        ids: &[String],
        in_hook: bool,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let is_id = |id: &String| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        if let Some(id) = ids.iter().find(|id| !is_id(id)) {
            return Err(GitProblem::InvalidName(id.clone()).into());
        }
        if in_hook && let Some(hook) = self.push_hook() {
            let unusable = |err: std::io::Error| GitFailure {
                message: format!("{}: {err}", hook.display()),
                ..Default::default()
            };
            let text = std::fs::read_to_string(&hook).map_err(unusable)?;
            if let Some(text) = with_call(&text) {
                std::fs::write(&hook, text).map_err(unusable)?;
            }
        }
        let args = ["lfs", "push", "--object-id", remote];
        ids.chunks(AT_ONCE)
            .try_for_each(|ids| self.launch(self.command().args(args).args(ids), None, cancelled))
    }

    /// The hook that git runs before a push, if there is one.
    fn push_hook(&self) -> Option<PathBuf> {
        let path = self.read(&["rev-parse", "--git-path", "hooks/pre-push"])?;
        let path = self.root.join(path);
        path.exists().then_some(path)
    }

    /// Whether the hook is a script of this repository alone, that git runs, and that can call
    /// Git LFS.
    fn can_change(&self, hook: &Path) -> bool {
        let own = self.read(&["rev-parse", "--git-common-dir"]);
        let own = own.map(|folder| self.root.join(folder).join("hooks").join(PRE_PUSH));
        let is_own = own.is_some_and(|own| match (host::canonical(&own), host::canonical(hook)) {
            (Ok(own), Ok(hook)) => own == hook,
            _ => false,
        });
        let is_run = hook
            .symlink_metadata()
            .is_ok_and(|hook| hook.is_file() && host::may_run(&hook));
        let text = std::fs::read_to_string(hook).unwrap_or_default();
        is_own && is_run && with_call(&text).is_some()
    }
}

pub(crate) fn calls_lfs(hook: &str) -> bool {
    hook.contains("git lfs") || hook.contains("git-lfs")
}

/// The hook, once it calls Git LFS before the rest; nothing when it does already, or is not
/// written for a shell.
pub(crate) fn with_call(hook: &str) -> Option<String> {
    let (first, rest) = shell_script(hook).filter(|_| !calls_lfs(hook))?;
    Some(format!("{first}{CALL}{rest}"))
}

/// The first line of a script written for a shell, and the others.
pub(crate) fn shell_script(script: &str) -> Option<(&str, &str)> {
    let end = script.find('\n').unwrap_or(script.len());
    let (first, rest) = script.split_at(end);
    let mut words = first.trim_end().strip_prefix("#!")?.split_whitespace();
    let mut shell = words.next()?.rsplit('/').next()?;
    if shell == "env" {
        shell = words.next()?;
    }
    let rest = rest.strip_prefix('\n').unwrap_or(rest);
    SHELLS.contains(&shell).then_some((first, rest))
}

/// Reads the `push id => path` lines of Git LFS.
fn to_send(list: &str) -> impl Iterator<Item = (String, String)> {
    list.lines().filter_map(|line| {
        let (id, path) = line.strip_prefix("push ")?.split_once(" => ")?;
        Some((id.to_owned(), path.to_owned()))
    })
}

/// The files that the server does not have: Git LFS only gives their ids, which `list` names.
fn missing_files(said: &str, list: &str) -> Vec<String> {
    let lines: Vec<&str> = said.lines().filter(|line| says_missing(line)).collect();
    // An id, a mark that says whether the file is there, then its path.
    let named = list.lines().filter_map(|line| {
        let (id, path) = line.split_once(' ')?;
        Some((id, path.get(2..)?))
    });
    let missing = named.filter(|(id, _)| lines.iter().any(|line| line.contains(id)));
    missing.map(|(_, path)| path.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hook_for_a_shell_can_call_git_lfs() {
        for first in ["#!/bin/sh", "#!/usr/bin/env bash", "#!/bin/bash -e"] {
            let text = with_call(&format!("{first}\necho mine\n")).unwrap();
            assert!(text.starts_with(first) && text.ends_with("fi\necho mine\n"));
            assert_eq!(with_call(&text), None);
        }
        for other in ["#!/usr/bin/env python3\n", "echo mine\n", ""] {
            assert_eq!(with_call(other), None);
        }
    }

    #[test]
    fn the_files_that_a_server_lacks_are_named() {
        let said = "[f693] Object does not exist on the server: [404] no\n\
                    [27dd] connection refused\nFailed to fetch some objects";
        let list = "f693 - my files/a.psd\n27dd - b.psd\n4355 * c.psd";
        assert_eq!(missing_files(said, list), ["my files/a.psd"]);
    }
}
