//! Uncommitted changes, read without writing anything: not even the index, as `git status` does.

use std::io::Read;
use std::path::{Path, PathBuf};

use fluxio_core::{
    ChangeArea, ChangeStatus, DiffLine, FileChange, FileDiff, Hunk, LfsSizes, LineEnding, LineKind,
    ReadError, WithoutLines, WorkingChanges,
};
use gix::bstr::{BStr, BString, ByteSlice};
use gix::config::Source;
use gix::diff::index::Change as Staged;
use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
use gix::index::entry::{Mode, Stage};
use gix::status::index_worktree::Item as Unstaged;
use gix::status::plumbing::index_as_worktree::{Change, EntryStatus};
use gix::status::{Item, Submodule, UntrackedFiles, tree_index::TrackRenames};
use gix::submodule::config::Ignore;

use crate::convert::{backend, text};
use crate::diff::{
    Contents, Renames, Side, content, hunks, is_binary, not_received, submodule_content,
};
use crate::host;
use crate::lfs;
use crate::on_demand;
use crate::programs::{Lfs, TerminalEnv};
use crate::versions::Stored;
use crate::without_lines::without_lines as lines_out;

/// A larger file on disk is not read: it is shown like a binary one.
const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;

/// Where the content of one side of a change is.
pub(crate) enum Place {
    Nowhere,
    Git(Side),
    Disk,
    Submodule(gix::ObjectId),
}

pub(crate) struct Found {
    pub(crate) area: ChangeArea,
    pub(crate) path: BString,
    pub(crate) old_path: Option<BString>,
    pub(crate) status: ChangeStatus,
    pub(crate) old: Place,
    pub(crate) new: Place,
}

impl Found {
    /// Name of the version that is on disk.
    fn path_on_disk(&self) -> &BStr {
        let old = self.old_path.as_ref();
        let old = old.filter(|_| matches!(self.old, Place::Disk));
        old.unwrap_or(&self.path).as_ref()
    }
}

pub fn changes(mut repo: gix::Repository, terminal: Terminal) -> Result<WorkingChanges, ReadError> {
    make_safe(&mut repo, terminal)?;
    let mut changes = WorkingChanges::default();
    let found = find(&repo)?;
    if found.is_empty() {
        return Ok(changes);
    }
    let mut disk = Disk::new(&repo)?;
    for found in found {
        let area = found.area;
        let change = file_change(&repo, &mut disk, found)?;
        match area {
            ChangeArea::Unstaged => changes.unstaged.push(change),
            ChangeArea::Staged => changes.staged.push(change),
        }
    }
    Ok(changes)
}

pub fn file_diff(
    mut repo: gix::Repository,
    terminal: Terminal,
    area: ChangeArea,
    path: &str,
) -> Result<FileDiff, ReadError> {
    make_safe(&mut repo, terminal)?;
    diff_of(&repo, find_file(&repo, area, path)?)
}

pub(crate) fn diff_of(repo: &gix::Repository, found: Found) -> Result<FileDiff, ReadError> {
    let contents = contents(repo, &mut Disk::new(repo)?, &found)?;
    Ok(contents.diff(text(&found.path), found.old_path.map(|p| text(&p))))
}

pub(crate) fn file_change(
    repo: &gix::Repository,
    disk: &mut Disk<'_>,
    found: Found,
) -> Result<FileChange, ReadError> {
    let contents = contents(repo, disk, &found);
    let (path, old_path) = (text(&found.path), found.old_path.map(|p| text(&p)));
    match contents {
        // A list never waits for the server.
        Err(ReadError::NotReceived { .. }) => Ok(not_received(path, old_path, found.status)),
        contents => Ok(contents?.change(path, old_path, found.status)),
    }
}

/// Gives what the terminal sets; it may take seconds, so it is asked only when needed.
pub type Terminal<'a> = &'a dyn Fn() -> TerminalEnv;

/// Changes the configuration in memory, so that reading a repository stays harmless, and finds the
/// programs of the user.
pub fn make_safe(repo: &mut gix::Repository, terminal: Terminal) -> Result<(), ReadError> {
    let uses_lfs = lfs::is_used(repo);
    let mut config = repo.config_snapshot_mut();
    // A filter is a program: only those the user set up for all repositories may run.
    let (from_repository, from_user): (Vec<_>, Vec<_>) = config
        .sections_and_ids()
        .filter(|(section, _)| section.header().name().eq_ignore_ascii_case(b"filter"))
        .partition(|(section, _)| {
            matches!(section.meta().source, Source::Local | Source::Worktree)
        });
    let ids = |sections: Vec<(_, _)>| sections.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
    let (from_repository, from_user) = (ids(from_repository), ids(from_user));
    for id in from_repository {
        config.remove_section_by_id(id);
    }
    let has_lfs = config.sections_by_name("filter").into_iter().flatten();
    let has_lfs = has_lfs
        .filter_map(|section| section.header().subsection_name())
        .any(|name| name == lfs::FILTER);
    let mut from_user = from_user;
    if !has_lfs && uses_lfs && terminal().lfs != Lfs::Missing {
        for (key, value) in lfs::SETTINGS {
            config
                .set_raw_value_by("filter", Some(lfs::FILTER.into()), key, value)
                .map_err(backend)?;
        }
        from_user.extend(config.sections_and_ids().last().map(|(_, id)| id));
    }
    // gix starts them itself, with the search path of this application.
    let path = (!from_user.is_empty()).then(|| terminal().path).flatten();
    if let Some(path) = path.filter(|path| std::env::var_os("PATH").as_ref() != Some(path)) {
        for id in from_user {
            let Some(mut filter) = config.section_mut_by_id(id) else {
                continue;
            };
            for key in ["clean", "smudge", "process"] {
                if let Some(command) = filter.value(key).filter(|command| !command.is_empty()) {
                    let command = host::with_search_path(&command, &path);
                    filter.set(key, command.as_bstr()).map_err(backend)?;
                }
            }
        }
    }
    // Without an answer, gix may create a link in the work tree to find out.
    let links = config.boolean("core.symlinks").ok().flatten();
    let links = links.unwrap_or(host::link_support());
    config
        .append_config([format!("core.symlinks={links}").as_str()], Source::Api)
        .map_err(backend)?;
    config.commit().map_err(backend)?;
    Ok(())
}

/// Every uncommitted change, sorted by path.
///
/// Where the files to compare are still on the server, only the exact renames are told.
fn find(repo: &gix::Repository) -> Result<Vec<Found>, ReadError> {
    find_from(repo, None)
}

/// The same, what is staged being compared with `tree` in place of the last commit.
pub(crate) fn find_from(
    repo: &gix::Repository,
    tree: Option<gix::ObjectId>,
) -> Result<Vec<Found>, ReadError> {
    match find_with(repo, tree, Renames::Similar) {
        Err(_) if on_demand::promisor(repo).is_some() => find_with(repo, tree, Renames::Exact),
        found => found,
    }
}

fn find_with(
    repo: &gix::Repository,
    tree: Option<gix::ObjectId>,
    renames: Renames,
) -> Result<Vec<Found>, ReadError> {
    if repo.workdir().is_none() {
        return Ok(Vec::new());
    }
    let index = repo.index_or_empty().map_err(backend)?;
    let is_conflict = |path: &BStr| in_conflict(&index, path);
    let mut status = repo.status(gix::progress::Discard).map_err(backend)?;
    if let Some(tree) = tree {
        status = status.head_tree(tree);
    }
    let items = status
        .untracked_files(UntrackedFiles::Files)
        .tree_index_track_renames(TrackRenames::Given(renames.rewrites()))
        // What is not committed inside a submodule belongs to the submodule.
        .index_worktree_submodules(Submodule::Given {
            ignore: Ignore::Dirty,
            check_dirty: true,
        })
        .into_iter(None)
        .map_err(backend)?;
    let mut found = Vec::new();
    for item in items {
        let change = match item.map_err(backend)? {
            Item::IndexWorktree(item) => unstaged(item),
            // A conflict is listed once, with the files to work on.
            Item::TreeIndex(change) if is_conflict(change.location()) => None,
            Item::TreeIndex(change) => Some(staged(change)),
        };
        found.extend(change);
    }
    found.sort_by(|a, b| (a.area, &a.path).cmp(&(b.area, &b.path)));
    Ok(found)
}

fn in_conflict(index: &gix::index::State, path: &BStr) -> bool {
    let stages = [Stage::Base, Stage::Ours, Stage::Theirs];
    let has = |stage: &Stage| index.entry_by_path_and_stage(path, *stage).is_some();
    stages.iter().any(has)
}

fn find_file(repo: &gix::Repository, area: ChangeArea, path: &str) -> Result<Found, ReadError> {
    let mut found = find(repo)?.into_iter();
    found
        .find(|found| found.area == area && text(&found.path) == path)
        .ok_or_else(|| ReadError::FileUnchanged(path.to_owned()))
}

/// Both versions of an uncommitted file.
pub(crate) fn sides(
    repo: &gix::Repository,
    area: ChangeArea,
    path: &str,
) -> Result<[Option<Stored>; 2], ReadError> {
    places(repo, find_file(repo, area, path)?)
}

pub(crate) fn places(
    repo: &gix::Repository,
    found: Found,
) -> Result<[Option<Stored>; 2], ReadError> {
    let root = repo.workdir().unwrap_or_else(|| repo.git_dir());
    let file = gix::path::from_bstr(found.path_on_disk()).map_err(backend)?;
    let file = root.join(file);
    Ok([found.old, found.new].map(|place| match place {
        Place::Git(side) => Stored::of(side),
        Place::Disk => Some(Stored::Disk(file.clone())),
        Place::Nowhere | Place::Submodule(_) => None,
    }))
}

fn git_side(id: gix::ObjectId, mode: Mode) -> Place {
    Place::Git(Side {
        id,
        is_submodule: mode.is_submodule(),
    })
}

fn unstaged(item: Unstaged) -> Option<Found> {
    let (path, status, old, new) = match item {
        Unstaged::Modification {
            entry,
            rela_path,
            status,
            ..
        } => {
            let indexed = git_side(entry.id, entry.mode);
            let (status, old, new) = match status {
                EntryStatus::Conflict { entries, .. } => {
                    let [_, ours, _] = *entries;
                    let ours = ours.map_or(Place::Nowhere, |ours| git_side(ours.id, ours.mode));
                    (ChangeStatus::Conflicted, ours, Place::Disk)
                }
                EntryStatus::Change(Change::Removed) => {
                    (ChangeStatus::Deleted, indexed, Place::Nowhere)
                }
                EntryStatus::Change(Change::SubmoduleModification(submodule)) => {
                    let new = submodule.checked_out_head_id;
                    let new = new.map_or(Place::Nowhere, Place::Submodule);
                    (ChangeStatus::Modified, indexed, new)
                }
                EntryStatus::Change(_) => (ChangeStatus::Modified, indexed, Place::Disk),
                EntryStatus::IntentToAdd => (ChangeStatus::Added, Place::Nowhere, Place::Disk),
                EntryStatus::NeedsUpdate(_) => return None,
            };
            (rela_path, status, old, new)
        }
        Unstaged::DirectoryContents { entry, .. } => {
            if !matches!(entry.status, gix::dir::entry::Status::Untracked) {
                return None;
            }
            let path = entry.rela_path;
            (path, ChangeStatus::Added, Place::Nowhere, Place::Disk)
        }
        // Not asked for: git only follows the renames that are staged.
        Unstaged::Rewrite { .. } => return None,
    };
    Some(Found {
        area: ChangeArea::Unstaged,
        path,
        old_path: None,
        status,
        old,
        new,
    })
}

fn staged(change: Staged) -> Found {
    let path = change.location().to_owned();
    let (old_path, status, old, new) = match change {
        Staged::Addition { entry_mode, id, .. } => {
            let new = git_side(id.into_owned(), entry_mode);
            (None, ChangeStatus::Added, Place::Nowhere, new)
        }
        Staged::Deletion { entry_mode, id, .. } => {
            let old = git_side(id.into_owned(), entry_mode);
            (None, ChangeStatus::Deleted, old, Place::Nowhere)
        }
        Staged::Modification {
            previous_entry_mode,
            previous_id,
            entry_mode,
            id,
            ..
        } => {
            let old = git_side(previous_id.into_owned(), previous_entry_mode);
            let new = git_side(id.into_owned(), entry_mode);
            (None, ChangeStatus::Modified, old, new)
        }
        Staged::Rewrite {
            entry_mode,
            id,
            copy: true,
            ..
        } => {
            let new = git_side(id.into_owned(), entry_mode);
            (None, ChangeStatus::Added, Place::Nowhere, new)
        }
        Staged::Rewrite {
            source_location,
            source_entry_mode,
            source_id,
            entry_mode,
            id,
            ..
        } => {
            let old = git_side(source_id.into_owned(), source_entry_mode);
            let new = git_side(id.into_owned(), entry_mode);
            let old_path = Some(source_location.into_owned());
            (old_path, ChangeStatus::Renamed, old, new)
        }
    };
    Found {
        area: ChangeArea::Staged,
        path,
        old_path,
        status,
        old,
        new,
    }
}

fn contents(
    repo: &gix::Repository,
    disk: &mut Disk<'_>,
    found: &Found,
) -> Result<Contents, ReadError> {
    let path = found.path_on_disk();
    let on_disk = [&found.old, &found.new].map(|place| matches!(place, Place::Disk));
    if on_disk.contains(&true) && lfs::keeps(&mut disk.attributes, path) {
        // Not read: Git LFS is there for files that are too large.
        let size = |place: &Place| match place {
            Place::Git(side) => Ok(lfs::size(&content(repo, Some(*side))?)),
            Place::Disk => Ok(lfs::size_on_disk(&disk.file(path)?)),
            Place::Nowhere | Place::Submodule(_) => Ok(None),
        };
        let (old, new) = (size(&found.old)?, size(&found.new)?);
        return Ok(Contents::Lfs(LfsSizes { old, new }));
    }
    Ok(match raw_contents(repo, disk, found)? {
        (Some(old), Some(new)) => Contents::new(old, new),
        _ => Contents::unreadable(),
    })
}

/// Content of a file; nothing for one that is too large.
pub(crate) type FileBytes = Option<Vec<u8>>;

/// Both versions of a file.
pub(crate) fn raw_contents(
    repo: &gix::Repository,
    disk: &mut Disk<'_>,
    found: &Found,
) -> Result<(FileBytes, FileBytes), ReadError> {
    let mut read = |place: &Place| match place {
        Place::Nowhere => Ok(Some(Vec::new())),
        Place::Git(side) => content(repo, Some(*side)).map(Some),
        Place::Submodule(id) => Ok(Some(submodule_content(*id))),
        Place::Disk => disk.read(found.path_on_disk()),
    };
    Ok((read(&found.old)?, read(&found.new)?))
}

/// Reads files of the work tree the way git would store them.
pub(crate) struct Disk<'r> {
    filters: gix::filter::Pipeline<'r>,
    attributes: gix::AttributeStack<'r>,
    index: gix::worktree::IndexPersistedOrInMemory,
    root: &'r Path,
}

impl<'r> Disk<'r> {
    pub(crate) fn new(repo: &'r gix::Repository) -> Result<Self, ReadError> {
        let (filters, index) = repo.filter_pipeline(None).map_err(backend)?;
        let attributes = repo.attributes_only(
            &index,
            gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
        );
        Ok(Self {
            filters,
            attributes: attributes.map_err(backend)?,
            index,
            root: repo.workdir().unwrap_or_else(|| repo.git_dir()),
        })
    }

    fn file(&self, path: &BStr) -> Result<PathBuf, ReadError> {
        Ok(self.root.join(gix::path::from_bstr(path).map_err(backend)?))
    }

    /// Nothing for a file that is too large; empty for one that has just gone, or a folder.
    fn read(&mut self, path: &BStr) -> Result<Option<Vec<u8>>, ReadError> {
        let relative = gix::path::from_bstr(path);
        let relative = relative.map_err(backend)?;
        let file = self.root.join(&relative);
        let Ok(metadata) = file.symlink_metadata() else {
            return Ok(Some(Vec::new()));
        };
        if metadata.is_symlink() {
            let target = std::fs::read_link(&file).unwrap_or_default();
            return Ok(Some(target.as_os_str().as_encoded_bytes().to_vec()));
        }
        if !metadata.is_file() {
            return Ok(Some(Vec::new()));
        }
        if metadata.len() > MAX_FILE_SIZE {
            return Ok(None);
        }
        let Ok(source) = std::fs::File::open(&file) else {
            return Ok(None);
        };
        let converted = self.filters.convert_to_git(source, &relative, &self.index);
        let mut data = Vec::new();
        match converted.map_err(backend)? {
            ToGitOutcome::Unchanged(mut file) => file.read_to_end(&mut data),
            ToGitOutcome::Process(mut output) => output.read_to_end(&mut data),
            ToGitOutcome::Buffer(buffer) => {
                data.extend_from_slice(buffer.as_bytes());
                Ok(data.len())
            }
        }
        .map_err(backend)?;
        Ok(Some(data))
    }
}

/// A file of the work tree.
pub(crate) struct OnDisk {
    pub(crate) raw: Vec<u8>,
    /// The same as git would store it.
    pub(crate) stored: Vec<u8>,
}

impl Disk<'_> {
    /// An ordinary file; nothing for one in conflict, or one that can only be taken as a whole.
    pub(crate) fn both_forms(&mut self, path: &BStr) -> Result<Option<OnDisk>, ReadError> {
        let place = self.file(path)?;
        let is_file = place.symlink_metadata().is_ok_and(|found| found.is_file());
        if !is_file || in_conflict(&self.index, path) || lfs::keeps(&mut self.attributes, path) {
            return Ok(None);
        }
        let Some(stored) = self.read(path)? else {
            return Ok(None);
        };
        let raw = std::fs::read(place).map_err(backend)?;
        Ok(Some(OnDisk { raw, stored }))
    }
}

/// A file whose diff can be taken line by line.
struct Splittable {
    found: Found,
    mode: &'static str,
    new: String,
    hunks: Vec<Hunk>,
}

impl Splittable {
    fn read(repo: &gix::Repository, area: ChangeArea, path: &str) -> Result<Self, ReadError> {
        let found = find_file(repo, area, path)?;
        let whole_only = || ReadError::NotSplittable(path.to_owned());
        let mode = file_mode(repo, &found).ok_or_else(whole_only)?;
        if found.status == ChangeStatus::Conflicted {
            return Err(whole_only());
        }
        let (old, new) = raw_contents(repo, &mut Disk::new(repo)?, &found)?;
        let as_text = |data: Option<Vec<u8>>| {
            let data = data.filter(|data| !is_binary(data))?;
            String::from_utf8(data).ok()
        };
        let (Some(old), Some(new)) = (as_text(old), as_text(new)) else {
            return Err(whole_only());
        };
        let hunks = hunks(&old, &new);
        Ok(Self {
            found,
            mode,
            new,
            hunks,
        })
    }

    /// The changed lines among `selected`, and whether they are the whole change. What was on
    /// screen must still be there: otherwise other lines would be taken.
    fn select<'l>(
        &self,
        selected: &'l [DiffLine],
        path: &str,
    ) -> Result<(Vec<&'l DiffLine>, bool), ReadError> {
        let changed = |line: &&DiffLine| line.kind != LineKind::Context;
        let lines = || self.hunks.iter().flat_map(|h| &h.lines).filter(changed);
        let selected: Vec<&DiffLine> = selected.iter().filter(changed).collect();
        if selected.is_empty() || !selected.iter().all(|line| lines().any(|l| l == *line)) {
            return Err(ReadError::FileChanged(path.to_owned()));
        }
        let whole = lines().all(|line| selected.contains(&line));
        Ok((selected, whole))
    }
}

/// Patch that moves only the `selected` lines of a file out of `area`, to apply to the index: as it
/// is to stage them, in reverse to unstage them. `None` when they are the whole change.
pub fn partial_patch(
    mut repo: gix::Repository,
    terminal: Terminal,
    area: ChangeArea,
    path: &str,
    selected: &[DiffLine],
) -> Result<Option<Vec<u8>>, ReadError> {
    make_safe(&mut repo, terminal)?;
    let file = Splittable::read(&repo, area, path)?;
    let whole_only = || ReadError::NotSplittable(path.to_owned());
    // Unstaging part of a deletion would have to create the file again in the index.
    if area == ChangeArea::Staged && file.found.status == ChangeStatus::Deleted {
        return Err(whole_only());
    }
    let (selected, whole) = file.select(selected, path)?;
    if whole {
        return Ok(None);
    }
    let reverse = area == ChangeArea::Staged;
    let created = !reverse && matches!(file.found.old, Place::Nowhere);
    let mut patch = header(file.found.path.as_ref(), created.then_some(file.mode));
    let mut shift = 0;
    for hunk in &file.hunks {
        let part = partial_hunk(hunk, &selected, reverse, &mut shift);
        patch.extend(part.ok_or_else(whole_only)?);
    }
    Ok(Some(patch))
}

/// A file on disk, as it is and without the `selected` lines of its diff that is not staged. `None`
/// when the file is to be put back whole.
pub fn without_lines(
    mut repo: gix::Repository,
    terminal: Terminal,
    path: &str,
    selected: &[DiffLine],
) -> Result<Option<WithoutLines>, ReadError> {
    make_safe(&mut repo, terminal)?;
    let file = Splittable::read(&repo, ChangeArea::Unstaged, path)?;
    let (selected, whole) = file.select(selected, path)?;
    // Only git knows how to write again a whole file; a new one becomes empty.
    if whole && file.found.status != ChangeStatus::Added {
        return Ok(None);
    }
    let whole_only = || ReadError::NotSplittable(path.to_owned());
    if file.found.status == ChangeStatus::Deleted {
        return Err(whole_only());
    }
    let place = Disk::new(&repo)?.file(file.found.path.as_ref())?;
    let before = std::fs::read(place).map_err(backend)?;
    let after = lines_out(&before, &file.new, &file.hunks, &selected).ok_or_else(whole_only)?;
    Ok(Some(WithoutLines { before, after }))
}

/// Mode of an ordinary file; none for a link or a submodule.
fn file_mode(repo: &gix::Repository, found: &Found) -> Option<&'static str> {
    let index = repo.index_or_empty().ok()?;
    let executable = match index.entry_by_path(found.path.as_ref()) {
        Some(entry) if entry.mode == Mode::FILE => false,
        Some(entry) if entry.mode == Mode::FILE_EXECUTABLE => true,
        Some(_) => return None,
        None => {
            let file = repo
                .workdir()?
                .join(gix::path::from_bstr(&found.path).ok()?);
            let metadata = file.symlink_metadata().ok().filter(|m| m.is_file())?;
            host::is_executable(&metadata)
        }
    };
    Some(if executable { "100755" } else { "100644" })
}

/// Names the file, quoted as git does, so that any name is read back as it is.
fn header(path: &BStr, created: Option<&str>) -> Vec<u8> {
    let quoted = |prefix: &str| {
        let mut name = format!("\"{prefix}").into_bytes();
        for &byte in path.as_bytes() {
            match byte {
                b'"' | b'\\' => name.extend([b'\\', byte]),
                0..0x20 | 0x7f.. => name.extend(format!("\\{byte:03o}").bytes()),
                _ => name.push(byte),
            }
        }
        name.push(b'"');
        name
    };
    let (old, new) = (quoted("a/"), quoted("b/"));
    let mut lines = vec![[b"diff --git ".as_slice(), &old, b" ", &new].concat()];
    match created {
        Some(mode) => {
            lines.push(format!("new file mode {mode}").into_bytes());
            lines.push(b"--- /dev/null".to_vec());
        }
        None => lines.push([b"--- ".as_slice(), &old].concat()),
    }
    lines.push([b"+++ ".as_slice(), &new].concat());
    lines.push(Vec::new());
    lines.join(&b'\n')
}

/// The part of a hunk with only the selected changes: empty without any, `None` when a last line
/// without newline would end up in the middle.
fn partial_hunk(
    hunk: &Hunk,
    selected: &[&DiffLine],
    reverse: bool,
    shift: &mut i64,
) -> Option<Vec<u8>> {
    // The side the patch is applied to keeps all its lines: those not selected become context.
    let (kept, dropped) = match reverse {
        false => (LineKind::Removed, LineKind::Added),
        true => (LineKind::Added, LineKind::Removed),
    };
    let lines: Vec<(LineKind, &DiffLine)> = hunk
        .lines
        .iter()
        .filter_map(|line| match line.kind {
            LineKind::Context => Some((LineKind::Context, line)),
            kind if selected.contains(&line) => Some((kind, line)),
            kind if kind == kept => Some((LineKind::Context, line)),
            kind => {
                debug_assert_eq!(kind, dropped);
                None
            }
        })
        .collect();
    if lines.iter().all(|(kind, _)| *kind == LineKind::Context) {
        return Some(Vec::new());
    }
    for other_side in [LineKind::Added, LineKind::Removed] {
        let mut side = lines.iter().filter(|(kind, _)| *kind != other_side).rev();
        side.next();
        if side.any(|(_, line)| line.ending == LineEnding::None) {
            return None;
        }
    }
    let count = |other_side| lines.iter().filter(|(kind, _)| *kind != other_side).count() as i64;
    let (old_lines, new_lines) = (count(LineKind::Added), count(LineKind::Removed));
    // Line before which the hunk starts, on the side it is applied to.
    let before = |start: u32, lines: u32| i64::from(start) - i64::from(lines > 0);
    let (old_before, new_before) = match reverse {
        false => {
            let old = before(hunk.old_start, hunk.old_lines);
            (old, old + *shift)
        }
        true => {
            let new = before(hunk.new_start, hunk.new_lines);
            (new - *shift, new)
        }
    };
    *shift += new_lines - old_lines;
    let start = |before: i64, lines: i64| before + i64::from(lines > 0);
    let mut part = format!(
        "@@ -{},{old_lines} +{},{new_lines} @@\n",
        start(old_before, old_lines),
        start(new_before, new_lines)
    );
    for (kind, line) in lines {
        part.push(match kind {
            LineKind::Context => ' ',
            LineKind::Added => '+',
            LineKind::Removed => '-',
        });
        part.push_str(&line.content);
        part.push_str(match line.ending {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::None => "\n\\ No newline at end of file\n",
        });
    }
    Some(part.into_bytes())
}
