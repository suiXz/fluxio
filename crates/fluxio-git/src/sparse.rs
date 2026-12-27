//! The folders of a repository that are on the disk, and the others.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use fluxio_core::{OnDisk, ReadError, SparseTree};
use gix::bstr::ByteSlice;
use gix::index::entry::Flags;

use crate::convert::backend;
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;

/// What the work tree leaves out; nothing when it holds everything.
pub fn sparse_tree(repo: &gix::Repository) -> Result<Option<SparseTree>, ReadError> {
    if repo.config_snapshot().boolean("core.sparseCheckout") != Some(true) {
        return Ok(None);
    }
    // Each work tree has its own.
    let Ok(patterns) = std::fs::read(repo.git_dir().join("info/sparse-checkout")) else {
        return Ok(None);
    };
    let index = repo.index_or_empty().map_err(backend)?;
    let (mut top, mut left_out) = (BTreeSet::new(), HashSet::new());
    for entry in index.entries() {
        let path = entry.path(&index).to_str_lossy();
        if let Some((folder, _)) = path.split_once('/')
            && !top.contains(folder)
        {
            top.insert(folder.to_owned());
        }
        if entry.flags.contains(Flags::SKIP_WORKTREE) {
            left_out.insert(path.into_owned());
        }
    }
    Ok(Some(SparseTree {
        on_disk: read_patterns(&patterns.to_str_lossy()),
        top: top.into_iter().collect(),
        left_out,
    }))
}

/// Path of every file and submodule of the index, on the disk or not.
pub fn all_paths(repo: &gix::Repository) -> Result<Vec<String>, ReadError> {
    let index = repo.index_or_empty().map_err(backend)?;
    let paths = index.entries().iter();
    let mut paths: Vec<String> = paths
        .map(|entry| entry.path(&index).to_str_lossy().into_owned())
        .collect();
    paths.dedup();
    Ok(paths)
}

/// The folders that git wrote as patterns: `/a/` for one, then `!/a/*/` when only the files right
/// in it are there.
fn read_patterns(text: &str) -> OnDisk {
    let mut lines = text.lines().filter(|line| !line.is_empty());
    if (lines.next(), lines.next()) != (Some("/*"), Some("!/*/")) {
        return OnDisk::Patterns;
    }
    let mut folders = Vec::new();
    for line in lines {
        let around = line
            .strip_prefix("!/")
            .and_then(|line| line.strip_suffix("/*/"));
        if let Some(around) = around {
            // It follows the line of the same folder.
            if folders.pop() != unescaped(around) {
                return OnDisk::Patterns;
            }
            continue;
        }
        let folder = line
            .strip_prefix('/')
            .and_then(|line| line.strip_suffix('/'));
        match folder.and_then(unescaped) {
            Some(folder) => folders.push(folder),
            None => return OnDisk::Patterns,
        }
    }
    OnDisk::Folders(folders)
}

/// The name of a folder, whose special characters follow a `\`; nothing for a real pattern.
fn unescaped(pattern: &str) -> Option<String> {
    let (mut name, mut letters) = (String::new(), pattern.chars());
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => name.push(letters.next()?),
            '*' | '?' | '[' => return None,
            letter => name.push(letter),
        }
    }
    Some(name)
}

/// The folders as `sparse-checkout set --stdin` reads them, one by line.
pub(crate) fn written(folders: &[String]) -> Vec<u8> {
    let line = |folder: &String| {
        let name = folder.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{}\"\n", name.replace('\n', "\\n"))
    };
    folders.iter().map(line).collect::<String>().into_bytes()
}

/// The files and whole folders that git ignores: it deletes them along with the folder they are in.
pub fn ignored_files(program: &Path, env: &TerminalEnv, root: &Path) -> Vec<String> {
    let mut command = process::git(program, env, root);
    command.args(["ls-files", "-z", "--others", "--ignored"]);
    command.args(["--exclude-standard", "--directory"]);
    let never = AtomicBool::new(false);
    let listed = process::run(&mut command, None, &never, true, Stop::Kill, |_| {});
    let listed = listed.map(|[_, listed]| listed).unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    for path in listed.split('\0').filter(|path| !path.is_empty()) {
        let is_told = |folder: &String| folder.ends_with('/') && path.starts_with(folder.as_str());
        if !found.last().is_some_and(is_told) {
            found.push(path.to_owned());
        }
    }
    found
}
