//! Several uncommitted files chosen together, in one of the two groups.

use std::collections::HashSet;

use fluxio_core::{ChangeArea, ChangeStatus, FileChange};

/// The files chosen in a group; choosing one in the other group starts again there. Kept by path,
/// to hold when the files are read again. A file in conflict is only chosen alone.
#[derive(Clone, Debug, Default)]
pub struct FileSelection {
    area: Option<ChangeArea>,
    paths: HashSet<String>,
    /// Where a range starts: the last file chosen by itself.
    anchor: Option<String>,
    /// The last file chosen: the one whose diff is shown.
    current: Option<String>,
}

fn place(files: &[FileChange], path: Option<&String>) -> Option<usize> {
    files.iter().position(|file| Some(&file.path) == path)
}

fn joins(file: &FileChange) -> bool {
    file.status != ChangeStatus::Conflicted
}

impl FileSelection {
    pub fn area(&self) -> Option<ChangeArea> {
        self.area
    }

    pub fn holds(&self, area: ChangeArea, path: &str) -> bool {
        self.area == Some(area) && self.paths.contains(path)
    }

    /// How many files of a group are chosen.
    pub fn count(&self, area: ChangeArea) -> usize {
        match self.area == Some(area) {
            true => self.paths.len(),
            false => 0,
        }
    }

    /// Chooses a file alone.
    pub fn choose(&mut self, area: ChangeArea, path: &str) {
        self.area = Some(area);
        self.paths = HashSet::from([path.to_owned()]);
        self.anchor = Some(path.to_owned());
        self.current = Some(path.to_owned());
    }

    /// Adds the file at `index` to the chosen ones of its group, or takes it out.
    pub fn toggle(&mut self, area: ChangeArea, files: &[FileChange], index: usize) {
        let Some(file) = files.get(index) else {
            return;
        };
        if !self.joins_others(area, files, file) {
            return self.choose(area, &file.path);
        }
        // One file stays chosen.
        if self.paths.len() == 1 && self.paths.contains(&file.path) {
            return;
        }
        if !self.paths.remove(&file.path) {
            self.paths.insert(file.path.clone());
        }
        self.anchor = Some(file.path.clone());
        self.current = Some(file.path.clone());
    }

    /// Takes the files from the last one chosen by itself to the one at `index`.
    pub fn extend_to(&mut self, area: ChangeArea, files: &[FileChange], index: usize) {
        let Some(file) = files.get(index) else {
            return;
        };
        let start = place(files, self.anchor.as_ref());
        let Some(start) = start.filter(|_| self.joins_others(area, files, file)) else {
            return self.choose(area, &file.path);
        };
        let range = &files[start.min(index)..=start.max(index)];
        let joined = range.iter().filter(|file| joins(file));
        self.paths = joined.map(|file| file.path.clone()).collect();
        self.current = Some(file.path.clone());
    }

    /// One file further from the start of the range, or one less when it comes back to it; gives
    /// the file reached.
    pub fn step(&mut self, files: &[FileChange], down: bool) -> Option<String> {
        let area = self.area?;
        let current = place(files, self.current.as_ref())?;
        let next = match down {
            true => (current + 1..files.len()).find(|index| joins(&files[*index])),
            false => (0..current).rfind(|index| joins(&files[*index])),
        }?;
        self.extend_to(area, files, next);
        self.current.clone()
    }

    /// Forgets the files that left the group.
    pub fn retain(&mut self, files: &[FileChange]) {
        let there = |path: &String| place(files, Some(path)).is_some();
        self.paths.retain(there);
        self.anchor = self.anchor.take().filter(there);
        self.current = self.current.take().filter(there);
        if self.paths.is_empty() {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether `file` can be chosen with the files that are already.
    fn joins_others(&self, area: ChangeArea, files: &[FileChange], file: &FileChange) -> bool {
        let mut chosen = files.iter().filter(|file| self.holds(area, &file.path));
        self.count(area) > 0 && joins(file) && chosen.all(joins)
    }
}
