//! Which files are given to Git LFS: the patterns of the `.gitattributes` files.

use std::collections::HashMap;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gix::bstr::{BStr, ByteSlice};
use gix::worktree::stack::state::attributes::Source;

use crate::lfs::{ATTRIBUTES, FILTER, MAX_POINTER, pointed_size};
use crate::rules::{RuleChange, RuleScope};

/// What gives files to Git LFS, after a pattern.
const GIVES: &str = "filter=lfs diff=lfs merge=lfs -text";
const SPACE: &str = "[[:space:]]";

/// A pattern whose files Git LFS keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedPattern {
    /// Given from the top of the repository.
    pub pattern: String,
    /// The files that git follows, and their whole size.
    pub files: usize,
    pub size: u64,
    /// The file that holds it, and its line there.
    file: PathBuf,
    line: Vec<u8>,
}

/// The pattern for `path`, given from the top of the repository, or for more files.
pub fn pattern(scope: RuleScope, path: &str) -> Option<String> {
    let target = scope.target(path)?;
    let pattern = match scope {
        RuleScope::File => escape(path),
        RuleScope::Extension => return Some(format!("*.{}", escape(target))),
        RuleScope::Folder => format!("{}/**", escape(target)),
    };
    // Without any `/`, it would also be for its namesakes in other folders.
    let is_loose = !pattern.contains('/') || pattern.starts_with(['#', '!', '"']);
    Some(match is_loose {
        true => format!("/{pattern}"),
        false => pattern,
    })
}

/// Keeps git from reading a name as a pattern.
fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '*' | '?' | '[') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Gives the files of a pattern to Git LFS from now on: their last versions show up as changed,
/// those of the history stay as they are.
pub fn track(root: &Path, pattern: &str) -> Result<RuleChange> {
    let pattern = pattern.trim().replace([' ', '\t'], SPACE);
    let change = RuleChange::add(root.join(ATTRIBUTES), &format!("{pattern} {GIVES}"))?;
    wake_files(root)?;
    Ok(change)
}

/// Takes the files of a pattern back from Git LFS from now on.
pub fn untrack(root: &Path, tracked: &TrackedPattern) -> Result<RuleChange> {
    let change = RuleChange::remove(tracked.file.clone(), |line| line == tracked.line)?;
    wake_files(root)?;
    Ok(change)
}

/// Undoes either; false when the file has changed since, and is left alone.
pub fn undo(root: &Path, change: &RuleChange) -> Result<bool> {
    let is_undone = change.undo()?;
    if is_undone {
        wake_files(root)?;
    }
    Ok(is_undone)
}

/// The patterns whose files Git LFS keeps, in the order git reads them.
pub fn patterns(root: &Path) -> Result<Vec<TrackedPattern>> {
    let repo = gix::open(root).map_err(Error::other)?;
    let index = repo.index_or_empty().map_err(Error::other)?;
    let nested = index.entries().iter().map(|entry| entry.path(&index));
    let nested = nested.filter(|path| path.ends_with(b"/.gitattributes"));
    let nested = nested.filter_map(|path| gix::path::from_bstr(path).ok());
    let mut patterns = Vec::new();
    let mut places = HashMap::new();
    for relative in std::iter::once(Path::new(ATTRIBUTES).into()).chain(nested) {
        let file = root.join(&relative);
        let folder = relative.parent().unwrap_or(Path::new(""));
        let text = std::fs::read(&file).unwrap_or_default();
        for (number, line) in text.split_inclusive(|byte| *byte == b'\n').enumerate() {
            let Some(pattern) = given(line) else {
                continue;
            };
            places.insert((relative.to_path_buf(), number + 1), patterns.len());
            patterns.push(TrackedPattern {
                pattern: from_top(folder, &pattern),
                files: 0,
                size: 0,
                file: file.clone(),
                line: line.to_vec(),
            });
        }
    }
    each_file(&repo, |_, size, giver| {
        let place = giver.and_then(|(file, line)| {
            let file = file.strip_prefix(root).unwrap_or(file);
            places.get(&(file.to_path_buf(), line))
        });
        if let Some(place) = place {
            let pattern = &mut patterns[*place];
            pattern.files += 1;
            pattern.size += size.pointed.unwrap_or(size.stored);
        }
    })?;
    Ok(patterns)
}

/// The pattern of a line that gives files to Git LFS.
fn given(line: &[u8]) -> Option<String> {
    let line = line.to_str().ok()?.trim();
    let (pattern, attributes) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => line.split_once([' ', '\t'])?,
    };
    let gives = attributes
        .split_whitespace()
        .any(|word| word == "filter=lfs");
    let is_rule = !pattern.is_empty() && !pattern.starts_with('#');
    (gives && is_rule).then(|| pattern.replace(SPACE, " "))
}

fn from_top(folder: &Path, pattern: &str) -> String {
    if folder.as_os_str().is_empty() {
        return pattern.to_owned();
    }
    let folder = folder.display().to_string().replace('\\', "/");
    format!("{folder}/{}", pattern.trim_start_matches('/'))
}

/// The size of what git has of a file, and of the one it stands for when it is a pointer.
struct Size {
    stored: u64,
    pointed: Option<u64>,
}

/// Goes through the files that git follows, with the file and the line that give each to Git LFS.
fn each_file(
    repo: &gix::Repository,
    mut each: impl FnMut(&BStr, Size, Option<(&Path, usize)>),
) -> Result<()> {
    let index = repo.index_or_empty().map_err(Error::other)?;
    let source = Source::WorktreeThenIdMapping;
    let attributes = repo.attributes_only(&index, source);
    let mut attributes = attributes.map_err(Error::other)?;
    let mut found = attributes.selected_attribute_matches(["filter"]);
    for entry in index.entries() {
        let has_no_text =
            entry.mode.is_submodule() || entry.mode == gix::index::entry::Mode::SYMLINK;
        if has_no_text || entry.stage_raw() != 0 {
            continue;
        }
        let path = entry.path(&index);
        found.reset();
        let platform = attributes.at_entry(path, None).map_err(Error::other)?;
        platform.matching_attributes(&mut found);
        let giver = found.iter_selected().find_map(|found| {
            let is_lfs = found.assignment.state.as_bstr() == Some(FILTER.into());
            let file = is_lfs.then_some(found.location.source)?;
            Some((
                file.unwrap_or(Path::new("")),
                found.location.sequence_number,
            ))
        });
        let Ok(header) = repo.find_header(entry.id) else {
            continue;
        };
        let stored = header.size();
        let pointed = match stored <= MAX_POINTER {
            true => repo
                .find_object(entry.id)
                .ok()
                .and_then(|object| pointed_size(&object.data)),
            false => None,
        };
        each(path, Size { stored, pointed }, giver);
    }
    Ok(())
}

/// Makes git look again at the files that it does not have the way the patterns ask: it would only
/// do so once they change.
fn wake_files(root: &Path) -> Result<()> {
    let repo = gix::open(root).map_err(Error::other)?;
    let mut files = Vec::new();
    each_file(&repo, |path, size, giver| {
        if giver.is_some() != size.pointed.is_some() {
            files.extend(gix::path::from_bstr(path).map(|path| root.join(path)));
        }
    })?;
    for file in files {
        // One that is deleted or read-only is left as it is.
        let opened = std::fs::File::options().append(true).open(file);
        let _ = opened.and_then(|file| file.set_modified(SystemTime::now()));
    }
    Ok(())
}
