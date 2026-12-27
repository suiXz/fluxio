//! The three versions of a file in conflict, read from the index, and who each side comes from.

use std::path::Path;

use fluxio_core::{
    ChunkKind, ConflictFile, ConflictShape, Conflicts, GitRef, Head, OperationKind, ReadError,
    SideLabel, ThreeWay,
};
use gix::bstr::ByteSlice;
use gix::index::entry::{Mode, Stage};

use crate::convert::backend;
use crate::diff::is_binary;
use crate::three_way::three_way;

/// Who the two columns come from, the same for every file of an operation.
struct Sides {
    left: SideLabel,
    right: SideLabel,
    left_is_ours: bool,
}

fn sides(repo: &gix::Repository) -> Result<Sides, ReadError> {
    let rebasing = crate::operation::operation(repo).map(|o| o.kind) == Some(OperationKind::Rebase);
    let (left, right) = labels(repo, rebasing)?;
    Ok(Sides {
        left,
        right,
        left_is_ours: !rebasing,
    })
}

pub(crate) fn conflict(repo: &gix::Repository, path: &str) -> Result<ConflictFile, ReadError> {
    let index = repo.index_or_empty().map_err(backend)?;
    read_file(repo, &index, path, || sides(repo))
}

/// Every file in conflict, with its sides read once.
pub(crate) fn conflicts(repo: &gix::Repository) -> Result<Conflicts, ReadError> {
    let index = repo.index_or_empty().map_err(backend)?;
    let unmerged = index.entries().iter();
    let unmerged = unmerged.filter(|entry| entry.stage() != Stage::Unconflicted);
    let files = unmerged.clone().filter(|entry| entry.mode != Mode::COMMIT);
    // Asked to the server together, not one file after the other.
    crate::on_demand::need(repo, files.map(|entry| entry.id))?;
    let mut paths: Vec<_> = unmerged.map(|entry| entry.path(&index)).collect();
    paths.dedup();
    let sides = sides(repo)?;
    let mut files = Vec::new();
    for path in paths {
        let same = || {
            Ok(Sides {
                left: sides.left.clone(),
                right: sides.right.clone(),
                ..sides
            })
        };
        // Git says by itself what Fluxio cannot name.
        let Ok(path) = path.to_str() else { continue };
        match read_file(repo, &index, path, same) {
            // Deleted by both sides: there is nothing to keep.
            Err(ReadError::NotInConflict(_)) => {}
            file => files.push(file?),
        }
    }
    Ok(Conflicts {
        left: sides.left,
        right: sides.right,
        left_is_ours: sides.left_is_ours,
        files,
    })
}

fn read_file(
    repo: &gix::Repository,
    index: &gix::index::State,
    path: &str,
    sides: impl FnOnce() -> Result<Sides, ReadError>,
) -> Result<ConflictFile, ReadError> {
    let entries = [Stage::Base, Stage::Ours, Stage::Theirs]
        .into_iter()
        .filter_map(|stage| index.entry_by_path_and_stage(path.as_bytes().as_bstr(), stage));
    let files = entries.filter(|entry| entry.mode != Mode::COMMIT);
    crate::on_demand::need(repo, files.map(|entry| entry.id))?;
    // A link or a submodule is not text to merge, whatever its content.
    let mut whole_only = false;
    let mut blob = |stage| -> Result<Option<Vec<u8>>, ReadError> {
        let Some(entry) = index.entry_by_path_and_stage(path.as_bytes().as_bstr(), stage) else {
            return Ok(None);
        };
        whole_only |= !matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE);
        // A submodule commit is in the submodule, not in this repository.
        if entry.mode == Mode::COMMIT {
            return Ok(Some(crate::diff::submodule_content(entry.id)));
        }
        Ok(Some(crate::on_demand::blob(repo, entry.id)?))
    };
    let (base, ours, theirs) = (blob(Stage::Base)?, blob(Stage::Ours)?, blob(Stage::Theirs)?);
    let versions = [Stage::Base, Stage::Ours, Stage::Theirs].map(|stage| {
        let entry = index.entry_by_path_and_stage(path.as_bytes().as_bstr(), stage);
        entry.map(|entry| entry.id.to_string())
    });
    if ours.is_none() && theirs.is_none() {
        return Err(ReadError::NotInConflict(path.to_owned()));
    }
    let Sides {
        left,
        right,
        left_is_ours,
    } = sides()?;
    let shape = match (&ours, &theirs) {
        (None, _) => ConflictShape::Deleted {
            by_left: left_is_ours,
        },
        (_, None) => ConflictShape::Deleted {
            by_left: !left_is_ours,
        },
        (Some(ours), Some(theirs)) => {
            let base = base.unwrap_or_default();
            let texts = [&base, ours, theirs].map(|data| text_of(data));
            match texts {
                _ if whole_only => ConflictShape::Binary,
                [Some(base), Some(ours), Some(theirs)] => {
                    let three = three_way(base, ours, theirs);
                    ConflictShape::Text(if left_is_ours { three } else { swapped(three) })
                }
                _ => ConflictShape::Binary,
            }
        }
    };
    Ok(ConflictFile {
        path: path.to_owned(),
        left,
        right,
        left_is_ours,
        shape,
        versions,
    })
}

/// The text of a file that can be shown; none for a binary, for text that is not UTF-8, or for
/// the pointer git-lfs keeps in place of a large file.
fn text_of(data: &[u8]) -> Option<&str> {
    let text = (!is_binary(data))
        .then(|| std::str::from_utf8(data).ok())
        .flatten()?;
    (!text.starts_with("version https://git-lfs.github.com/spec/")).then_some(text)
}

/// The same blocks, the sides exchanged.
fn swapped(three: ThreeWay) -> ThreeWay {
    let chunks = three.chunks.into_iter().map(|mut chunk| {
        std::mem::swap(&mut chunk.ours, &mut chunk.theirs);
        chunk.kind = match chunk.kind {
            ChunkKind::Ours => ChunkKind::Theirs,
            ChunkKind::Theirs => ChunkKind::Ours,
            kind => kind,
        };
        chunk
    });
    ThreeWay {
        chunks: chunks.collect(),
        base: three.base,
        ours: three.theirs,
        theirs: three.ours,
    }
}

/// Left is your work, right is what comes in.
fn labels(repo: &gix::Repository, rebasing: bool) -> Result<(SideLabel, SideLabel), ReadError> {
    let refs = crate::refs::refs(repo)?;
    let git_dir = repo.git_dir();
    if rebasing {
        let dir = ["rebase-merge", "rebase-apply"]
            .map(|dir| git_dir.join(dir))
            .into_iter()
            .find(|dir| dir.is_dir())
            .unwrap_or_default();
        let branch = read(&dir.join("head-name")).unwrap_or_default();
        let branch = branch.strip_prefix("refs/heads/").unwrap_or(&branch);
        let mine = read(&git_dir.join("REBASE_HEAD"));
        let left = SideLabel {
            name: branch.to_owned(),
            summary: mine.map(|id| summary(repo, &id)).unwrap_or_default(),
        };
        let onto = read(&dir.join("onto")).unwrap_or_default();
        return Ok((left, commit_label(repo, &refs, &onto)));
    }
    let left = match crate::refs::head(repo)? {
        Head::Branch { name, target } => SideLabel {
            name,
            summary: summary(repo, target.as_str()),
        },
        Head::Detached { target } => commit_label(repo, &refs, target.as_str()),
        Head::Unborn { name } => SideLabel {
            name,
            summary: String::new(),
        },
    };
    if git_dir.join("rebase-apply/applying").exists() {
        let title = read(&git_dir.join("rebase-apply/final-commit"));
        let right = SideLabel {
            summary: title.unwrap_or_default(),
            ..SideLabel::default()
        };
        return Ok((left, right));
    }
    // Empty when git stopped on something else, such as a stash.
    let incoming = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"]
        .into_iter()
        .find_map(|name| read(&git_dir.join(name)))
        .or_else(|| Some(crate::actions::squashed_branch(git_dir)?.to_string()));
    let right = incoming.map_or_else(SideLabel::default, |id| commit_label(repo, &refs, &id));
    Ok((left, right))
}

/// A branch or tag on the commit, local ones first, or its short SHA.
fn commit_label(repo: &gix::Repository, refs: &[GitRef], id: &str) -> SideLabel {
    let named = refs
        .iter()
        .find(|r| r.target.as_str() == id && !r.name.ends_with("/HEAD"));
    let name = named.map_or_else(|| id.chars().take(7).collect(), |r| r.name.clone());
    SideLabel {
        name,
        summary: summary(repo, id),
    }
}

fn summary(repo: &gix::Repository, id: &str) -> String {
    let commit = gix::ObjectId::from_hex(id.as_bytes())
        .ok()
        .and_then(|id| repo.find_commit(id).ok());
    let message = commit.and_then(|commit| commit.message().ok().map(|m| m.summary().to_string()));
    message.unwrap_or_default()
}

/// The first line of a file git leaves in its folder.
fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().next()?.trim().to_owned())
}
