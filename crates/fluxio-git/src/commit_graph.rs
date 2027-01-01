//! The commit-graph of git: a summary of the commits, with which a long history is read at once.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_core::{GitRef, History, ReadError, RefKind};

use crate::actions::{Git, GitFailure};
use crate::convert::{backend, object_id};
use crate::host;

/// What git keeps for a repository, and what is not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitGraph {
    /// The folder of git that all the worktrees share.
    pub shared: PathBuf,
    /// Its size in bytes; nothing when there is none.
    pub size: Option<u64>,
    /// Commits of the branches and the tags, in it or not.
    pub commits: usize,
    /// Those that are not in it.
    pub missing: usize,
    pub barrier: Option<Barrier>,
}

/// Why git would not write one, or would not read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Barrier {
    /// The start of the history was never received.
    Shallow,
    /// `core.commitGraph` is off.
    TurnedOff,
    /// Some commits stand for others, with `git replace`.
    Replaced,
}

/// Looks at the commit-graph of the repository at `root`, whose whole history is `history`.
pub fn read(root: &Path, history: &History, refs: &[GitRef]) -> Result<CommitGraph, ReadError> {
    let repo = gix::open(root).map_err(backend)?;
    let info = info_folder(&repo);
    let size = size(&info);
    // A damaged one holds nothing that can be read.
    let graph = size.and_then(|_| repo.commit_graph().ok());
    // Git leaves out what only HEAD or an old stash leads to.
    let tips = refs.iter().filter(|r| r.kind != RefKind::Stash);
    let reached = history.reached(tips.filter_map(|r| history.row_of(&r.target)));
    let (mut commits, mut missing) = (0, 0);
    for row in (0..reached.len()).filter(|row| reached[*row]) {
        commits += 1;
        let id = object_id(&history.id(row));
        let is_there = id.is_some_and(|id| graph.as_ref().is_some_and(|g| g.lookup(id).is_some()));
        missing += usize::from(!is_there);
    }
    Ok(CommitGraph {
        shared: host::canonical(repo.common_dir()).unwrap_or_else(|_| repo.common_dir().into()),
        size,
        commits,
        missing,
        barrier: barrier(&repo)?,
    })
}

fn barrier(repo: &gix::Repository) -> Result<Option<Barrier>, ReadError> {
    if repo.is_shallow().map_err(backend)? {
        return Ok(Some(Barrier::Shallow));
    }
    if repo.config_snapshot().boolean("core.commitGraph") == Some(false) {
        return Ok(Some(Barrier::TurnedOff));
    }
    let replaced = repo.references().map_err(backend)?;
    let mut replaced = replaced.prefixed("refs/replace/").map_err(backend)?;
    Ok(replaced.next().map(|_| Barrier::Replaced))
}

fn info_folder(repo: &gix::Repository) -> PathBuf {
    repo.objects.store_ref().path().join("info")
}

/// The single file, and the folder of those that git writes in several parts.
fn places(info: &Path) -> [PathBuf; 2] {
    [info.join("commit-graph"), info.join("commit-graphs")]
}

fn size(info: &Path) -> Option<u64> {
    let [file, folder] = places(info);
    let parts = fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = parts.filter_map(|part| part.metadata().ok());
    let sizes = sizes.chain(file.metadata()).filter(fs::Metadata::is_file);
    let sizes: Vec<u64> = sizes.map(|about| about.len()).collect();
    (!sizes.is_empty()).then(|| sizes.iter().sum())
}

/// Takes it away: it holds nothing that is not in the commits.
pub fn delete(root: &Path) -> io::Result<()> {
    let repo = gix::open(root).map_err(io::Error::other)?;
    let [file, folder] = places(&info_folder(&repo));
    let parts = fs::read_dir(&folder).into_iter().flatten().flatten();
    for file in parts.map(|part| part.path()).chain([file]) {
        match fs::remove_file(&file) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    match fs::remove_dir(&folder) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

impl Git {
    /// Writes the commit-graph, with every commit that a ref leads to.
    pub fn write_commit_graph(&self) -> Result<(), GitFailure> {
        let mut command = self.command();
        command.args(["commit-graph", "write", "--reachable"]);
        self.launch(&mut command, None, &AtomicBool::new(false))
    }
}
