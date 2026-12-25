//! All the files of a commit, folder by folder, and what they hold.

use fluxio_core::{CommitId, EntryKind, FileContent, ReadError, TreeEntry};
use gix::ObjectId;
use gix::bstr::ByteSlice;
use gix::objs::tree::EntryMode;

use crate::convert::{backend, text};
use crate::diff::{commit_tree, is_binary};
use crate::lfs;

fn kind_of(mode: EntryMode) -> EntryKind {
    if mode.is_tree() {
        EntryKind::Folder
    } else if mode.is_commit() {
        EntryKind::Submodule
    } else {
        EntryKind::File
    }
}

fn not_there(commit: &CommitId, path: &str) -> ReadError {
    ReadError::FileNotInCommit {
        commit: commit.clone(),
        path: path.to_owned(),
    }
}

/// What a folder holds, the root when it has no name: its folders, then its files.
pub fn folder(
    repo: &gix::Repository,
    id: &CommitId,
    folder: &str,
) -> Result<Vec<TreeEntry>, ReadError> {
    let root = commit_tree(repo, id)?;
    let (tree, start) = match folder {
        "" => (root, String::new()),
        folder => {
            let entry = root.lookup_entry_by_path(folder).map_err(backend)?;
            let entry = entry.filter(|entry| entry.mode().is_tree());
            let entry = entry.ok_or_else(|| not_there(id, folder))?;
            let tree = repo.find_tree(entry.object_id()).map_err(backend)?;
            (tree, format!("{folder}/"))
        }
    };
    let mut entries = Vec::new();
    for entry in tree.iter() {
        let entry = entry.map_err(backend)?;
        let kind = kind_of(entry.mode());
        let mut name = entry.filename().to_str_lossy().into_owned();
        if kind == EntryKind::Folder {
            name = with_only_folders(repo, entry.object_id(), name)?;
        }
        entries.push(TreeEntry {
            path: format!("{start}{name}"),
            name,
            kind,
        });
    }
    entries.sort_by(|a, b| {
        (a.kind.min(EntryKind::File), &a.name).cmp(&(b.kind.min(EntryKind::File), &b.name))
    });
    Ok(entries)
}

/// The name of a folder, with the ones under it as long as each only holds the next.
fn with_only_folders(
    repo: &gix::Repository,
    mut id: ObjectId,
    mut name: String,
) -> Result<String, ReadError> {
    loop {
        let tree = repo.find_tree(id).map_err(backend)?;
        let mut entries = tree.iter();
        let (Some(first), None) = (entries.next(), entries.next()) else {
            return Ok(name);
        };
        let first = first.map_err(backend)?;
        if !first.mode().is_tree() {
            return Ok(name);
        }
        name = format!("{name}/{}", first.filename().to_str_lossy());
        id = first.object_id();
    }
}

/// Path of every file of a commit, without the submodules.
pub fn all(repo: &gix::Repository, id: &CommitId) -> Result<Vec<String>, ReadError> {
    let files = commit_tree(repo, id)?
        .traverse()
        .breadthfirst
        .files()
        .map_err(backend)?;
    let files = files.into_iter();
    let files = files.filter(|entry| kind_of(entry.mode) == EntryKind::File);
    let mut paths: Vec<String> = files.map(|entry| text(&entry.filepath)).collect();
    paths.sort();
    Ok(paths)
}

pub fn content(
    repo: &gix::Repository,
    id: &CommitId,
    path: &str,
) -> Result<FileContent, ReadError> {
    let entry = commit_tree(repo, id)?
        .lookup_entry_by_path(path)
        .map_err(backend)?;
    let entry = entry.filter(|entry| kind_of(entry.mode()) == EntryKind::File);
    let entry = entry.ok_or_else(|| not_there(id, path))?;
    let data = repo
        .find_blob(entry.object_id())
        .map_err(backend)?
        .take_data();
    if let Some(size) = lfs::pointed_size(&data) {
        return Ok(FileContent::Large(size));
    }
    if is_binary(&data) {
        return Ok(FileContent::Binary);
    }
    let lines = data.split_inclusive(|&byte| byte == b'\n').map(|line| {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        text(line.strip_suffix(b"\r").unwrap_or(line))
    });
    Ok(FileContent::Text(lines.collect()))
}
