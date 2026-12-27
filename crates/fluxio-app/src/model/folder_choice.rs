//! The folders of a repository to keep on the disk, as they are ticked.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use fluxio_core::OnDisk;

use super::file_tree::is_inside;

/// How a folder is ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    On,
    /// Only some of the folders in it.
    Partly,
    Off,
}

/// A folder of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub path: String,
    pub depth: usize,
    /// Files in it, at any depth.
    pub files: usize,
    /// Whether it holds other folders.
    pub has_folders: bool,
}

#[derive(Clone, Debug)]
pub struct FolderChoice {
    /// Every folder, each one before what it holds.
    folders: Vec<FolderRow>,
    files: Vec<String>,
    /// Lost with the folder they are in; a whole folder ends with `/`.
    ignored: Vec<String>,
    before: BTreeSet<String>,
    /// Whether patterns written by hand chose the files until now.
    pub by_patterns: bool,
    chosen: BTreeSet<String>,
    unfolded: HashSet<String>,
}

impl FolderChoice {
    /// The choice as it is now: `on_disk` is missing when everything is there.
    pub fn new(files: Vec<String>, ignored: Vec<String>, on_disk: Option<&OnDisk>) -> Self {
        let folders = folders_of(&files);
        let top = folders.iter().filter(|folder| folder.depth == 0);
        let before: BTreeSet<String> = match on_disk {
            Some(OnDisk::Folders(chosen)) => chosen.iter().cloned().collect(),
            _ => top.map(|folder| folder.path.clone()).collect(),
        };
        let around = |folder: &&FolderRow| before.iter().any(|path| is_inside(path, &folder.path));
        let unfolded = folders.iter().filter(around);
        Self {
            unfolded: unfolded.map(|folder| folder.path.clone()).collect(),
            by_patterns: on_disk == Some(&OnDisk::Patterns),
            chosen: before.clone(),
            before,
            folders,
            files,
            ignored,
        }
    }

    /// The folders in sight.
    pub fn rows(&self) -> impl Iterator<Item = &FolderRow> {
        self.folders.iter().filter(|folder| {
            let mut around = folders_around(&folder.path);
            around.all(|path| self.unfolded.contains(path))
        })
    }

    pub fn is_unfolded(&self, folder: &str) -> bool {
        self.unfolded.contains(folder)
    }

    pub fn fold_or_unfold(&mut self, folder: &str) {
        if !self.unfolded.remove(folder) {
            self.unfolded.insert(folder.to_owned());
        }
    }

    pub fn mark(&self, folder: &str) -> Mark {
        let mut around = folders_around(folder);
        if self.chosen.contains(folder) || around.any(|path| self.chosen.contains(path)) {
            Mark::On
        } else if self.chosen.iter().any(|path| is_inside(path, folder)) {
            Mark::Partly
        } else {
            Mark::Off
        }
    }

    /// Unticks a folder, or ticks it with all it holds.
    pub fn toggle(&mut self, folder: &str) {
        if self.mark(folder) == Mark::On {
            self.chosen = self.without(folder);
        } else {
            self.tick(folder);
        }
    }

    pub fn tick(&mut self, folder: &str) {
        let mut folder = folder.to_owned();
        loop {
            self.chosen.retain(|path| !is_inside(path, &folder));
            self.chosen.insert(folder.clone());
            // A folder whose folders are all there is there itself.
            let Some((parent, _)) = folder.rsplit_once('/') else {
                return;
            };
            if !self.folders_in(parent).all(|f| self.chosen.contains(f)) {
                return;
            }
            folder = parent.to_owned();
        }
    }

    /// The choice once a ticked folder is not: the ones next to it stay.
    fn without(&self, folder: &str) -> BTreeSet<String> {
        let mut chosen = self.chosen.clone();
        if chosen.remove(folder) {
            return chosen;
        }
        let around = folders_around(folder).find(|path| chosen.contains(*path));
        let Some(around) = around.map(str::to_owned) else {
            return chosen;
        };
        chosen.remove(&around);
        let split = folders_around(folder).filter(|path| path.len() >= around.len());
        for parent in split {
            let beside = self.folders_in(parent);
            let beside = beside.filter(|path| *path != folder && !is_inside(folder, path));
            chosen.extend(beside.map(str::to_owned));
        }
        chosen
    }

    /// The folders right in this one.
    fn folders_in<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = &'a str> {
        let paths = self.folders.iter().map(|folder| folder.path.as_str());
        paths.filter(move |path| path.rsplit_once('/').is_some_and(|(at, _)| at == parent))
    }

    /// How many of these changed files keep a folder ticked: they would leave with it.
    pub fn held_by(&self, folder: &str, changed: &[&str]) -> usize {
        if changed.is_empty() || self.mark(folder) != Mark::On {
            return 0;
        }
        lost(&self.chosen, &self.without(folder), changed).count()
    }

    /// How many of these changed files the whole choice would remove from the disk.
    pub fn loses(&self, changed: &[&str]) -> usize {
        lost(&self.before, &self.chosen, changed).count()
    }

    /// The ignored files that git deletes with the folders that leave.
    pub fn ignored_lost(&self) -> Vec<&str> {
        let ignored: Vec<&str> = self.ignored.iter().map(String::as_str).collect();
        lost(&self.before, &self.chosen, &ignored).collect()
    }

    /// How many files will be on the disk.
    pub fn count(&self) -> usize {
        let on_disk = as_on_disk(&self.chosen);
        self.files.iter().filter(|path| on_disk.has(path)).count()
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    pub fn has_changed(&self) -> bool {
        self.by_patterns || self.before != self.chosen
    }

    /// The ticked folders; nothing when they all are.
    pub fn result(&self) -> Option<Vec<String>> {
        let mut top = self.folders.iter().filter(|folder| folder.depth == 0);
        let all = top.all(|folder| self.chosen.contains(&folder.path));
        (!all).then(|| self.chosen.iter().cloned().collect())
    }
}

fn as_on_disk(chosen: &BTreeSet<String>) -> OnDisk {
    OnDisk::Folders(chosen.iter().cloned().collect())
}

/// The files that are on the disk with a choice, and not with the next one.
fn lost<'a>(
    before: &BTreeSet<String>,
    after: &BTreeSet<String>,
    files: &[&'a str],
) -> impl Iterator<Item = &'a str> {
    let (before, after) = (as_on_disk(before), as_on_disk(after));
    let files = files.iter().copied();
    files.filter(move |file| {
        let path = file.trim_end_matches('/');
        before.has(path) && !after.has(path)
    })
}

/// The folders that a folder or a file is in, from the root.
fn folders_around(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

fn folders_of(files: &[String]) -> Vec<FolderRow> {
    // Compared by names: `a/b` comes before `a-b`.
    let mut counts: BTreeMap<Vec<&str>, (&str, usize)> = BTreeMap::new();
    for folder in files.iter().flat_map(|file| folders_around(file)) {
        let names = folder.split('/').collect();
        counts.entry(names).or_insert((folder, 0)).1 += 1;
    }
    let mut rows: Vec<FolderRow> = Vec::with_capacity(counts.len());
    for (names, (path, files)) in counts {
        let depth = names.len() - 1;
        if let Some(last) = rows.last_mut() {
            last.has_folders = depth > last.depth;
        }
        rows.push(FolderRow {
            path: path.to_owned(),
            depth,
            files,
            has_folders: false,
        });
    }
    rows
}
