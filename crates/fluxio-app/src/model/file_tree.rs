//! Changed files shown in their folders.

use std::collections::HashSet;

/// One row of a list of files, at its depth in the folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeRow {
    Folder(Folder),
    /// The file at this index of the list.
    File {
        index: usize,
        depth: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// From the root of the repository.
    pub path: String,
    /// From the folder above; a folder that only holds another one shares its row.
    pub name: String,
    pub depth: usize,
    pub open: bool,
    /// Files in it, at any depth.
    pub count: usize,
}

/// Whether a file is in a folder, at any depth.
pub fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The folders, then the files, at each depth; what is in a folded folder has no row.
pub fn file_tree(paths: &[&str], folded: &HashSet<&str>) -> Vec<TreeRow> {
    let mut files: Vec<(usize, &str)> = paths.iter().copied().enumerate().collect();
    // Puts together the files of a folder.
    files.sort_by(|(_, a), (_, b)| a.split('/').cmp(b.split('/')));
    let mut rows = Vec::new();
    add_level(&files, 0, 0, folded, &mut rows);
    rows
}

/// Adds the rows of `files`, which share the first `start` bytes of their paths.
fn add_level(
    files: &[(usize, &str)],
    start: usize,
    depth: usize,
    folded: &HashSet<&str>,
    rows: &mut Vec<TreeRow>,
) {
    for inside in files.chunk_by(|(_, a), (_, b)| {
        let folder = folder_at(a, start);
        folder.is_some() && folder == folder_at(b, start)
    }) {
        let Some(mut path) = folder_at(inside[0].1, start) else {
            continue;
        };
        while let Some(next) = folder_at(inside[0].1, path.len() + 1)
            && inside.iter().all(|(_, file)| is_inside(file, next))
        {
            path = next;
        }
        let open = !folded.contains(path);
        rows.push(TreeRow::Folder(Folder {
            path: path.to_owned(),
            name: path[start..].to_owned(),
            depth,
            open,
            count: inside.len(),
        }));
        if open {
            add_level(inside, path.len() + 1, depth + 1, folded, rows);
        }
    }
    let direct = files
        .iter()
        .filter(|(_, path)| !path[start..].contains('/'));
    rows.extend(direct.map(|&(index, _)| TreeRow::File { index, depth }));
}

/// The folder `path` goes through after its first `start` bytes.
fn folder_at(path: &str, start: usize) -> Option<&str> {
    let end = path.get(start..)?.find('/')?;
    Some(&path[..start + end])
}
