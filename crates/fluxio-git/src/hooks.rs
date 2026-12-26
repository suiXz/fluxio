//! The hooks of a repository: where they are, and which ones git runs.

use std::path::PathBuf;

use crate::convert::text;
use crate::host;

/// The hooks that run on the computer of the user, in the order of their work.
pub const KNOWN: [&str; 14] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-merge-commit",
    "post-merge",
    "post-checkout",
    "pre-rebase",
    "post-rewrite",
    "pre-push",
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-auto-gc",
];

/// The folder where git looks for hooks; it may not exist.
pub(crate) fn folder(repo: &gix::Repository) -> PathBuf {
    let config = repo.config_snapshot();
    let chosen = config.trusted_path("core.hooksPath").ok().flatten();
    match chosen {
        Some(path) => {
            let root = repo.workdir().unwrap_or_else(|| repo.git_dir());
            root.join(path)
        }
        None => repo.common_dir().join("hooks"),
    }
}

/// Names of the hooks that git runs, but the ones that only call Git LFS.
pub(crate) fn active(repo: &gix::Repository) -> Vec<String> {
    let folder = folder(repo);
    let is_active = |name: &&str| {
        let file = folder.join(name);
        let runs = std::fs::metadata(&file)
            .is_ok_and(|metadata| metadata.is_file() && host::may_run(&metadata));
        runs && !std::fs::read(&file).is_ok_and(|script| is_of_lfs(&text(&script)))
    };
    KNOWN
        .into_iter()
        .filter(is_active)
        .map(str::to_owned)
        .collect()
}

/// Whether a script does nothing else than what Git LFS writes in it.
fn is_of_lfs(script: &str) -> bool {
    let mut lines = script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .peekable();
    lines.peek().is_some()
        && lines.all(|line| line.contains("git-lfs") || line.starts_with("git lfs "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hooks_of_git_lfs_are_told_from_the_ones_that_call_it() {
        let own = "#!/bin/sh\ncommand -v git-lfs >/dev/null 2>&1 || { exit 2; }\ngit lfs pre-push \"$@\"\n";
        assert!(is_of_lfs(own));
        assert!(!is_of_lfs(&format!("{own}cargo test\n")));
        assert!(!is_of_lfs("#!/bin/sh\n"));
    }
}
