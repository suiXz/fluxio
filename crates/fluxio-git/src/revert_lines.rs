//! Takes back some lines that a commit changed, in the file as it is now, even if it moved on since.

use fluxio_core::{
    ChunkKind, CommitId, DiffLine, LineKind, ReadError, RevertedLines, ThreeWay, WithoutLines,
};
use gix::bstr::BStr;

use crate::diff::{Side, change_of, content, hunks, is_binary};
use crate::history::file_history;
use crate::three_way::three_way;
use crate::without_lines::{is_whole, on_disk, pair_lines, without_lines};
use crate::working::{Disk, Terminal, make_safe};

pub fn revert_lines(
    mut repo: gix::Repository,
    terminal: Terminal,
    id: &CommitId,
    path: &str,
    selected: &[DiffLine],
) -> Result<RevertedLines, ReadError> {
    let whole_only = || ReadError::NotSplittable(path.to_owned());
    let change = change_of(&repo, id, path)?;
    let text_of = |side: Option<Side>| -> Result<String, ReadError> {
        if side.is_some_and(|side| side.is_submodule) {
            return Err(whole_only());
        }
        as_text(content(&repo, side)?).ok_or_else(whole_only)
    };
    if change.new.is_none() {
        return Err(whole_only());
    }
    let (old, new) = (text_of(change.old)?, text_of(change.new)?);
    let hunks = hunks(&old, &new);
    let changed = |line: &&DiffLine| line.kind != LineKind::Context;
    let selected: Vec<&DiffLine> = selected.iter().filter(changed).collect();
    let is_there = |line: &&DiffLine| hunks.iter().any(|hunk| hunk.lines.contains(line));
    if selected.is_empty() || !selected.iter().all(is_there) {
        return Err(ReadError::FileChanged(path.to_owned()));
    }
    let wanted = without_lines(new.as_bytes(), &new, &hunks, &selected);
    let wanted = wanted.and_then(as_text).ok_or_else(whole_only)?;

    let Some(path) = name_now(&repo, id, path)? else {
        return Ok(RevertedLines::Gone);
    };
    make_safe(&mut repo, terminal)?;
    let whole_only = || ReadError::NotSplittable(path.clone());
    let on_disk = Disk::new(&repo)?.both_forms(BStr::new(&path))?;
    let on_disk = on_disk.ok_or_else(whole_only)?;
    let now = as_text(on_disk.stored).ok_or_else(whole_only)?;
    let before = on_disk.raw;
    let merged = three_way(&new, &now, &wanted);
    let has = |kind| merged.chunks.iter().any(|chunk| chunk.kind == kind);
    if has(ChunkKind::Conflict) {
        return Ok(RevertedLines::Changed { path });
    }
    if !has(ChunkKind::Theirs) {
        return Ok(RevertedLines::Already { path });
    }
    let after = merge(&before, &now, &merged).ok_or_else(whole_only)?;
    let content = WithoutLines { before, after };
    Ok(RevertedLines::Ready { path, content })
}

fn as_text(data: Vec<u8>) -> Option<String> {
    let data = Some(data).filter(|data| !is_binary(data))?;
    String::from_utf8(data).ok()
}

/// The name that the file has on disk today; none when it is gone.
fn name_now(
    repo: &gix::Repository,
    id: &CommitId,
    path: &str,
) -> Result<Option<String>, ReadError> {
    let Some(root) = repo.workdir() else {
        return Ok(None);
    };
    let is_there = |path: &String| root.join(path).symlink_metadata().is_ok();
    let same = Some(path.to_owned()).filter(is_there);
    if same.is_some() {
        return Ok(same);
    }
    let newest = file_history(repo, id, path)?.into_iter().next();
    Ok(newest.map(|revision| revision.path).filter(is_there))
}

/// The file with both sides, on its own bytes; `None` when a last line without newline would end up
/// in the middle.
fn merge(raw: &[u8], text: &str, merged: &ThreeWay) -> Option<Vec<u8>> {
    let (raw, converted) = pair_lines(raw, text)?;
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for chunk in &merged.chunks {
        match chunk.kind {
            ChunkKind::Theirs => {
                let theirs = merged.theirs.get(chunk.theirs.clone())?.iter();
                lines.extend(theirs.map(|line| on_disk(line, converted)));
            }
            _ => lines.extend(
                raw.get(chunk.ours.clone())?
                    .iter()
                    .map(|line| line.to_vec()),
            ),
        }
    }
    is_whole(&lines).then(|| lines.concat())
}
