//! A commit compared with the files on disk, whether they are staged or not.

use std::collections::BTreeMap;

use fluxio_core::{ChangeArea, ChangeStatus, CommitId, FileChange, FileDiff, ReadError};
use gix::bstr::{BStr, BString};

use crate::convert::{backend, text};
use crate::diff::{Side, commit_tree};
use crate::versions::Stored;
use crate::working::{self, Disk, Found, Place, Terminal};

pub fn changes(
    mut repo: gix::Repository,
    terminal: Terminal,
    from: &CommitId,
    backwards: bool,
) -> Result<Vec<FileChange>, ReadError> {
    working::make_safe(&mut repo, terminal)?;
    let found = find(&repo, from, backwards)?;
    let mut disk = Disk::new(&repo)?;
    found
        .into_iter()
        .map(|found| working::file_change(&repo, &mut disk, found))
        .collect()
}

pub fn file_diff(
    mut repo: gix::Repository,
    terminal: Terminal,
    from: &CommitId,
    backwards: bool,
    path: &str,
) -> Result<FileDiff, ReadError> {
    working::make_safe(&mut repo, terminal)?;
    working::diff_of(&repo, find_file(&repo, from, backwards, path)?)
}

/// Both versions of a file.
pub(crate) fn sides(
    repo: &gix::Repository,
    from: &CommitId,
    backwards: bool,
    path: &str,
) -> Result<[Option<Stored>; 2], ReadError> {
    working::places(repo, find_file(repo, from, backwards, path)?)
}

fn find_file(
    repo: &gix::Repository,
    from: &CommitId,
    backwards: bool,
    path: &str,
) -> Result<Found, ReadError> {
    let mut found = find(repo, from, backwards)?.into_iter();
    found
        .find(|found| text(&found.path) == path)
        .ok_or_else(|| ReadError::FileUnchanged(path.to_owned()))
}

/// Every file that differs, sorted by path.
fn find(repo: &gix::Repository, from: &CommitId, backwards: bool) -> Result<Vec<Found>, ReadError> {
    if repo.workdir().is_none() {
        return Err(ReadError::Backend("there are no files on disk".into()));
    }
    let tree = commit_tree(repo, from)?;
    let (indexed, on_disk): (Vec<_>, Vec<_>) = working::find_from(repo, Some(tree.id))?
        .into_iter()
        .partition(|found| found.area == ChangeArea::Staged);
    let mut found: BTreeMap<BString, Found> = indexed
        .into_iter()
        .map(|found| (found.path.clone(), found))
        .collect();
    let mut disk = Disk::new(repo)?;
    for change in on_disk {
        let indexed = found.remove(&change.path);
        // Without a change up to the index, what the index has is what the commit has.
        let is_settled = indexed.is_none() && change.status != ChangeStatus::Conflicted;
        let mut whole = match indexed {
            Some(indexed) => joined(indexed, change),
            None if is_settled => change,
            None => Found {
                old: in_tree(&tree, change.path.as_ref())?,
                ..change
            },
        };
        if !is_settled && !settle(repo, &mut disk, &mut whole)? {
            continue;
        }
        found.insert(whole.path.clone(), whole);
    }
    let mut found: Vec<_> = found.into_values().collect();
    if backwards {
        found.iter_mut().for_each(turn);
        found.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(found)
}

/// What changed up to the index, then up to the disk.
fn joined(indexed: Found, change: Found) -> Found {
    Found {
        old: indexed.old,
        old_path: indexed.old_path,
        ..change
    }
}

/// Says how a file changed from both its versions; false when it did not.
fn settle(
    repo: &gix::Repository,
    disk: &mut Disk<'_>,
    found: &mut Found,
) -> Result<bool, ReadError> {
    let is_absent = |place: &Place| matches!(place, Place::Nowhere);
    found.status = match (is_absent(&found.old), is_absent(&found.new)) {
        (true, true) => return Ok(false),
        (true, false) => ChangeStatus::Added,
        (false, true) => {
            // It is gone, whatever name it had in between.
            found.path = found.old_path.take().unwrap_or_else(|| found.path.clone());
            ChangeStatus::Deleted
        }
        (false, false) if found.old_path.is_some() => ChangeStatus::Renamed,
        (false, false) => {
            match working::raw_contents(repo, disk, found) {
                // Known once it is opened: a list never waits for the server.
                Err(ReadError::NotReceived { .. }) => {}
                contents => {
                    let (old, new) = contents?;
                    if old.is_some() && old == new {
                        return Ok(false);
                    }
                }
            }
            ChangeStatus::Modified
        }
    };
    Ok(true)
}

fn in_tree(tree: &gix::Tree<'_>, path: &BStr) -> Result<Place, ReadError> {
    let path = gix::path::from_bstr(path).map_err(backend)?;
    let entry = tree.lookup_entry_by_path(path).map_err(backend)?;
    Ok(entry.map_or(Place::Nowhere, |entry| {
        Place::Git(Side::new(entry.object_id(), entry.mode()))
    }))
}

/// The same change, the other way round.
fn turn(found: &mut Found) {
    std::mem::swap(&mut found.old, &mut found.new);
    if let Some(old_path) = &mut found.old_path {
        std::mem::swap(old_path, &mut found.path);
    }
    found.status = match found.status {
        ChangeStatus::Added => ChangeStatus::Deleted,
        ChangeStatus::Deleted => ChangeStatus::Added,
        other => other,
    };
}
