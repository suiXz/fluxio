use fluxio_core::{
    ChangeStatus, CommitDetails, CommitId, DiffLine, FileChange, FileDiff, Gap, Hunk, LfsSizes,
    LineKind, ReadError, SigningKind,
};
use gix::diff::blob::{Algorithm, Diff, InternedInput};
use gix::object::tree::EntryMode;

use crate::convert::{backend, object_id, text};
use crate::lfs;
use crate::on_demand;
use crate::versions::Stored;
use crate::walk::read_commit;

const CONTEXT_LINES: u32 = 3;
const BINARY_PROBE_BYTES: usize = 8000;
/// Lines of both versions together above which the time of a histogram diff can be felt.
const MANY_LINES: usize = 20_000;

/// One side of a change: a blob, or a submodule commit (git mode 160000).
#[derive(Clone, Copy)]
pub(crate) struct Side {
    pub(crate) id: gix::ObjectId,
    pub(crate) is_submodule: bool,
}

impl Side {
    pub(crate) fn new(id: gix::ObjectId, mode: EntryMode) -> Self {
        Self {
            id,
            is_submodule: mode.is_commit(),
        }
    }
}

/// A changed file between a commit and its first parent.
pub(crate) struct RawChange {
    pub(crate) path: String,
    pub(crate) old_path: Option<String>,
    status: ChangeStatus,
    pub(crate) old: Option<Side>,
    pub(crate) new: Option<Side>,
}

impl RawChange {
    fn stored(self) -> [Option<Stored>; 2] {
        [self.old, self.new].map(|side| side.and_then(Stored::of))
    }
}

pub fn commit_details(repo: &gix::Repository, id: &CommitId) -> Result<CommitDetails, ReadError> {
    let oid = find_commit_id(repo, id)?;
    let commit = read_commit(repo, oid)?;
    let (message, signed) = {
        let object = repo.find_commit(oid).map_err(backend)?;
        let read = object.decode().map_err(backend)?;
        let signature = read.extra_headers().pgp_signature();
        (
            text(object.message_raw_sloppy()),
            signature.map(signed_with),
        )
    };
    let changes = raw_changes(repo, oid)?
        .into_iter()
        .map(|raw| file_change(repo, raw))
        .collect::<Result<_, _>>()?;
    Ok(CommitDetails {
        commit,
        message,
        changes,
        signed,
    })
}

/// What made a signature, from its first line.
fn signed_with(signature: &gix::bstr::BStr) -> SigningKind {
    let starts = |start: &str| signature.trim_ascii_start().starts_with(start.as_bytes());
    if starts("-----BEGIN SSH SIGNATURE") {
        SigningKind::Ssh
    } else if starts("-----BEGIN PGP ") {
        SigningKind::Gpg
    } else {
        SigningKind::Other
    }
}

pub fn file_diff(repo: &gix::Repository, id: &CommitId, path: &str) -> Result<FileDiff, ReadError> {
    raw_diff(repo, change_of(repo, id, path)?)
}

/// Both versions of a file changed by a commit.
pub(crate) fn sides(
    repo: &gix::Repository,
    id: &CommitId,
    path: &str,
) -> Result<[Option<Stored>; 2], ReadError> {
    Ok(change_of(repo, id, path)?.stored())
}

pub(crate) fn change_of(
    repo: &gix::Repository,
    id: &CommitId,
    path: &str,
) -> Result<RawChange, ReadError> {
    let changes = raw_changes(repo, find_commit_id(repo, id)?)?;
    find_change(changes, id, path)
}

fn find_change(changes: Vec<RawChange>, id: &CommitId, path: &str) -> Result<RawChange, ReadError> {
    let not_found = || ReadError::FileNotInCommit {
        commit: id.clone(),
        path: path.to_owned(),
    };
    let mut changes = changes.into_iter();
    changes.find(|c| c.path == path).ok_or_else(not_found)
}

pub fn compare(
    repo: &gix::Repository,
    base: &CommitId,
    target: &CommitId,
) -> Result<Vec<FileChange>, ReadError> {
    let (old, new) = (commit_tree(repo, base)?, commit_tree(repo, target)?);
    tree_changes(repo, Some(&old), &new)?
        .into_iter()
        .map(|raw| file_change(repo, raw))
        .collect()
}

pub fn compare_file_diff(
    repo: &gix::Repository,
    base: &CommitId,
    target: &CommitId,
    path: &str,
) -> Result<FileDiff, ReadError> {
    raw_diff(repo, compared_change(repo, base, target, path)?)
}

/// Both versions of a file that differs between two commits.
pub(crate) fn compared_sides(
    repo: &gix::Repository,
    base: &CommitId,
    target: &CommitId,
    path: &str,
) -> Result<[Option<Stored>; 2], ReadError> {
    Ok(compared_change(repo, base, target, path)?.stored())
}

fn compared_change(
    repo: &gix::Repository,
    base: &CommitId,
    target: &CommitId,
    path: &str,
) -> Result<RawChange, ReadError> {
    let (old, new) = (commit_tree(repo, base)?, commit_tree(repo, target)?);
    find_change(tree_changes(repo, Some(&old), &new)?, target, path)
}

pub(crate) fn commit_tree<'r>(
    repo: &'r gix::Repository,
    id: &CommitId,
) -> Result<gix::Tree<'r>, ReadError> {
    let oid = find_commit_id(repo, id)?;
    repo.find_commit(oid)
        .map_err(backend)?
        .tree()
        .map_err(backend)
}

fn raw_diff(repo: &gix::Repository, raw: RawChange) -> Result<FileDiff, ReadError> {
    // Asked for together, so that they come together.
    let sides = [raw.old, raw.new].into_iter().flatten();
    let files = sides.filter(|side| !side.is_submodule);
    on_demand::need(repo, files.map(|side| side.id))?;
    let contents = Contents::new(content(repo, raw.old)?, content(repo, raw.new)?);
    Ok(contents.diff(raw.path, raw.old_path))
}

pub(crate) fn find_commit_id(
    repo: &gix::Repository,
    id: &CommitId,
) -> Result<gix::ObjectId, ReadError> {
    let not_found = || ReadError::CommitNotFound(id.clone());
    let oid = object_id(id).ok_or_else(not_found)?;
    match repo.try_find_object(oid).map_err(backend)? {
        Some(object) if object.kind.is_commit() => Ok(oid),
        _ => Err(not_found()),
    }
}

fn raw_changes(repo: &gix::Repository, oid: gix::ObjectId) -> Result<Vec<RawChange>, ReadError> {
    let commit = repo.find_commit(oid).map_err(backend)?;
    let tree = commit.tree().map_err(backend)?;
    // A missing parent (shallow clone boundary) is treated like a root commit, as git does.
    let parent = match commit.parent_ids().next() {
        Some(id) => repo.try_find_object(id).map_err(backend)?,
        None => None,
    };
    let parent_tree = match parent {
        Some(object) => Some(
            object
                .try_into_commit()
                .map_err(backend)?
                .tree()
                .map_err(backend)?,
        ),
        None => None,
    };
    let mut changes = tree_changes(repo, parent_tree.as_ref(), &tree)?;
    if let Some(new) = new_files_of_stash(repo, &commit) {
        changes.extend(tree_changes(repo, None, &new)?);
        changes.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(changes)
}

/// The new files of a stash: git keeps them apart, in a third parent that has no parent itself.
fn new_files_of_stash<'r>(
    repo: &'r gix::Repository,
    commit: &gix::Commit<'_>,
) -> Option<gix::Tree<'r>> {
    let parents: Vec<gix::ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();
    let [base, index, new] = parents.as_slice() else {
        return None;
    };
    let (index, new) = (repo.find_commit(*index).ok()?, repo.find_commit(*new).ok()?);
    let mut of_index = index.parent_ids().map(gix::Id::detach);
    let is_stash = of_index.next() == Some(*base) && of_index.next().is_none();
    (is_stash && new.parent_ids().next().is_none())
        .then(|| new.tree().ok())
        .flatten()
}

/// Which renames are told from a deletion and an addition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Renames {
    /// Those of files that changed a little too: their content is read.
    Similar,
    /// Those of files that did not change.
    Exact,
}

impl Renames {
    pub(crate) fn rewrites(self) -> gix::diff::Rewrites {
        let usual = gix::diff::Rewrites::default();
        match self {
            Self::Similar => usual,
            Self::Exact => gix::diff::Rewrites {
                percentage: None,
                ..usual
            },
        }
    }
}

/// Changed files from `old` (none: an empty tree) to `new`, with renames, sorted by path.
///
/// Where the files to compare are still on the server, only the exact renames are told.
pub(crate) fn tree_changes(
    repo: &gix::Repository,
    old: Option<&gix::Tree<'_>>,
    new: &gix::Tree<'_>,
) -> Result<Vec<RawChange>, ReadError> {
    match changes_with(repo, old, new, Renames::Similar) {
        Err(_) if on_demand::promisor(repo).is_some() => {
            changes_with(repo, old, new, Renames::Exact)
        }
        changes => changes,
    }
}

pub(crate) fn changes_with(
    repo: &gix::Repository,
    old: Option<&gix::Tree<'_>>,
    new: &gix::Tree<'_>,
    renames: Renames,
) -> Result<Vec<RawChange>, ReadError> {
    let mut options = gix::diff::Options::default().with_rewrites(Some(renames.rewrites()));
    options.track_path();
    let changes = repo
        .diff_tree_to_tree(old, Some(new), options)
        .map_err(backend)?;

    use gix::object::tree::diff::ChangeDetached as Change;
    let mut out: Vec<RawChange> = changes
        .into_iter()
        .filter_map(|change| match change {
            Change::Addition {
                location,
                entry_mode,
                id,
                ..
            } if !entry_mode.is_tree() => Some(RawChange {
                path: text(&location),
                old_path: None,
                status: ChangeStatus::Added,
                old: None,
                new: Some(Side::new(id, entry_mode)),
            }),
            Change::Deletion {
                location,
                entry_mode,
                id,
                ..
            } if !entry_mode.is_tree() => Some(RawChange {
                path: text(&location),
                old_path: None,
                status: ChangeStatus::Deleted,
                old: Some(Side::new(id, entry_mode)),
                new: None,
            }),
            Change::Modification {
                location,
                previous_entry_mode,
                previous_id,
                entry_mode,
                id,
            } if !entry_mode.is_tree() => Some(RawChange {
                path: text(&location),
                old_path: None,
                status: ChangeStatus::Modified,
                old: Some(Side::new(previous_id, previous_entry_mode)),
                new: Some(Side::new(id, entry_mode)),
            }),
            Change::Rewrite {
                source_location,
                source_entry_mode,
                source_id,
                location,
                entry_mode,
                id,
                copy,
                ..
            } if !entry_mode.is_tree() => Some(RawChange {
                path: text(&location),
                old_path: (!copy).then(|| text(&source_location)),
                status: if copy {
                    ChangeStatus::Added
                } else {
                    ChangeStatus::Renamed
                },
                old: (!copy).then(|| Side::new(source_id, source_entry_mode)),
                new: Some(Side::new(id, entry_mode)),
            }),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn file_change(repo: &gix::Repository, raw: RawChange) -> Result<FileChange, ReadError> {
    let sides = [raw.old, raw.new].map(|side| content(repo, side));
    let [old, new] = match sides {
        [Ok(old), Ok(new)] => [old, new],
        // A list never waits for the server.
        [Err(ReadError::NotReceived { .. }), _] | [_, Err(ReadError::NotReceived { .. })] => {
            return Ok(not_received(raw.path, raw.old_path, raw.status));
        }
        [Err(err), _] | [_, Err(err)] => return Err(err),
    };
    Ok(Contents::new(old, new).change(raw.path, raw.old_path, raw.status))
}

/// A change known by name only: what it changed is still on the server.
pub(crate) fn not_received(
    path: String,
    old_path: Option<String>,
    status: ChangeStatus,
) -> FileChange {
    FileChange {
        path,
        old_path,
        status,
        additions: 0,
        deletions: 0,
        is_binary: false,
        lfs: None,
        is_missing: true,
    }
}

/// Both versions of a file.
pub(crate) enum Contents {
    Text(String, String),
    Lfs(LfsSizes),
    Binary,
}

impl Contents {
    pub(crate) fn new(old: Vec<u8>, new: Vec<u8>) -> Self {
        if lfs::pointed_size(&old)
            .or(lfs::pointed_size(&new))
            .is_some()
        {
            return Self::Lfs(LfsSizes {
                old: lfs::size(&old),
                new: lfs::size(&new),
            });
        }
        match is_binary(&old) || is_binary(&new) {
            true => Self::Binary,
            false => Self::Text(text(&old), text(&new)),
        }
    }

    /// A file that is not read, shown like a binary one.
    pub(crate) fn unreadable() -> Self {
        Self::Binary
    }

    pub(crate) fn change(
        &self,
        path: String,
        old_path: Option<String>,
        status: ChangeStatus,
    ) -> FileChange {
        let (additions, deletions) = match self {
            Self::Text(old, new) => {
                let input = InternedInput::new(old.as_str(), new.as_str());
                let diff = line_diff(&input);
                (diff.count_additions(), diff.count_removals())
            }
            _ => (0, 0),
        };
        FileChange {
            path,
            old_path,
            status,
            additions,
            deletions,
            is_binary: !matches!(self, Self::Text(..)),
            lfs: self.lfs(),
            is_missing: false,
        }
    }

    fn lfs(&self) -> Option<LfsSizes> {
        match self {
            Self::Lfs(sizes) => Some(*sizes),
            _ => None,
        }
    }

    pub(crate) fn diff(&self, path: String, old_path: Option<String>) -> FileDiff {
        let hunks = match self {
            Self::Text(old, new) => Some(hunks(old, new)),
            _ => None,
        };
        let gaps = match (self, &hunks) {
            (Self::Text(_, new), Some(hunks)) => gaps(new, hunks),
            _ => Vec::new(),
        };
        FileDiff {
            path,
            old_path,
            is_binary: hunks.is_none(),
            lfs: self.lfs(),
            hunks: hunks.unwrap_or_default(),
            gaps,
        }
    }
}

/// File content of one side; a submodule shows as git does: `Subproject commit <id>`.
pub(crate) fn content(repo: &gix::Repository, side: Option<Side>) -> Result<Vec<u8>, ReadError> {
    match side {
        None => Ok(Vec::new()),
        Some(Side {
            id,
            is_submodule: true,
        }) => Ok(submodule_content(id)),
        Some(Side { id, .. }) => on_demand::blob(repo, id),
    }
}

pub(crate) fn submodule_content(id: gix::ObjectId) -> Vec<u8> {
    format!("Subproject commit {}\n", id.to_hex()).into_bytes()
}

pub(crate) fn is_binary(data: &[u8]) -> bool {
    data.iter().take(BINARY_PROBE_BYTES).any(|&b| b == 0)
}

pub(crate) fn line_diff<T: AsRef<[u8]> + Eq + std::hash::Hash>(input: &InternedInput<T>) -> Diff {
    // The time of a histogram diff grows with the lines times the changes; git's own does not.
    let algorithm = match input.before.len() + input.after.len() {
        ..MANY_LINES => Algorithm::Histogram,
        _ => Algorithm::Myers,
    };
    let mut diff = Diff::compute(algorithm, input);
    diff.postprocess_lines(input);
    diff
}

/// Unified hunks with `CONTEXT_LINES` of context, merging changes whose contexts touch.
pub(crate) fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    let input = InternedInput::new(old, new);
    let diff = line_diff(&input);
    let before = |i: u32| input.interner[input.before[i as usize]];
    let after = |i: u32| input.interner[input.after[i as usize]];
    let old_len = input.before.len() as u32;

    let mut groups: Vec<Vec<gix::diff::blob::Hunk>> = Vec::new();
    for hunk in diff.hunks() {
        match groups.last_mut() {
            Some(group)
                if hunk.before.start - group.last().unwrap().before.end <= 2 * CONTEXT_LINES =>
            {
                group.push(hunk)
            }
            _ => groups.push(vec![hunk]),
        }
    }

    groups
        .into_iter()
        .map(|group| {
            let (first, last) = (&group[0], &group[group.len() - 1]);
            let old_from = first.before.start.saturating_sub(CONTEXT_LINES);
            let old_to = (last.before.end + CONTEXT_LINES).min(old_len);
            let new_from = first.after.start - (first.before.start - old_from);
            let new_to = last.after.end + (old_to - last.before.end);

            let mut lines = Vec::new();
            let (mut o, mut n) = (old_from, new_from);
            let context_until = |o: &mut u32, n: &mut u32, end: u32, lines: &mut Vec<DiffLine>| {
                while *o < end {
                    lines.push(DiffLine::new(
                        LineKind::Context,
                        Some(*o + 1),
                        Some(*n + 1),
                        before(*o),
                    ));
                    *o += 1;
                    *n += 1;
                }
            };
            for hunk in &group {
                context_until(&mut o, &mut n, hunk.before.start, &mut lines);
                for i in hunk.before.clone() {
                    lines.push(DiffLine::new(
                        LineKind::Removed,
                        Some(i + 1),
                        None,
                        before(i),
                    ));
                }
                for j in hunk.after.clone() {
                    lines.push(DiffLine::new(LineKind::Added, None, Some(j + 1), after(j)));
                }
                o = hunk.before.end;
                n = hunk.after.end;
            }
            context_until(&mut o, &mut n, old_to, &mut lines);

            let (old_lines, new_lines) = (old_to - old_from, new_to - new_from);
            Hunk {
                old_start: if old_lines == 0 {
                    old_from
                } else {
                    old_from + 1
                },
                old_lines,
                new_start: if new_lines == 0 {
                    new_from
                } else {
                    new_from + 1
                },
                new_lines,
                lines,
            }
        })
        .collect()
}

/// The unchanged lines before each hunk, then after the last one, read in the new version.
fn gaps(new: &str, hunks: &[Hunk]) -> Vec<Gap> {
    let mut lines = new.split_inclusive('\n');
    let (mut old_start, mut new_start) = (1, 1);
    let mut gaps = Vec::new();
    for hunk in hunks {
        // An empty side is placed after a line, not on one.
        let first = match hunk.new_lines {
            0 => hunk.new_start + 1,
            _ => hunk.new_start,
        };
        let hidden = first - new_start;
        gaps.push(Gap {
            old_start,
            new_start,
            text: lines.by_ref().take(hidden as usize).collect(),
        });
        old_start += hidden + hunk.old_lines;
        new_start += hidden + hunk.new_lines;
        lines.by_ref().take(hunk.new_lines as usize).for_each(drop);
    }
    if !hunks.is_empty() {
        gaps.push(Gap {
            old_start,
            new_start,
            text: lines.collect(),
        });
    }
    gaps
}
