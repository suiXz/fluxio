//! Files that Git LFS keeps: git only has a pointer to them, a few lines of text.

use std::path::{Path, PathBuf};

use gix::bstr::{BStr, ByteSlice};

/// How every pointer starts.
const POINTER: &[u8] = b"version https://git-lfs.github.com/spec/";
/// Name of its filter, in the settings of git and in the attributes of a file.
pub(crate) const FILTER: &str = "lfs";
/// What `git lfs install` writes in the settings of the user.
pub(crate) const SETTINGS: [(&str, &str); 4] = [
    ("clean", "git-lfs clean -- %f"),
    ("smudge", "git-lfs smudge -- %f"),
    ("process", "git-lfs filter-process"),
    ("required", "true"),
];
/// A pointer is never larger.
pub(crate) const MAX_POINTER: u64 = 1024;
pub(crate) const ATTRIBUTES: &str = ".gitattributes";

/// Size of the file that these bytes stand for, when they are a pointer.
pub(crate) fn pointed_size(data: &[u8]) -> Option<u64> {
    if data.len() as u64 > MAX_POINTER || !data.starts_with(POINTER) {
        return None;
    }
    let size = data.lines().find_map(|line| line.strip_prefix(b"size "))?;
    size.to_str().ok()?.trim().parse().ok()
}

/// Id of the file that these bytes stand for, when they are a pointer.
fn pointed_id(data: &[u8]) -> Option<&str> {
    pointed_size(data)?;
    let id = data
        .lines()
        .find_map(|line| line.strip_prefix(b"oid sha256:"))?;
    let id = id.to_str().ok()?.trim();
    let is_id = id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_id.then_some(id)
}

/// Where Git LFS puts the file of a pointer once it has it.
pub(crate) fn object(repo: &gix::Repository, pointer: &[u8]) -> Option<PathBuf> {
    let id = pointed_id(pointer)?;
    let chosen = repo.config_snapshot().string("lfs.storage");
    let chosen = chosen.and_then(|folder| Some(PathBuf::from(folder.to_str().ok()?)));
    let folder = chosen.unwrap_or_else(|| PathBuf::from("lfs"));
    let objects = repo.common_dir().join(folder).join("objects");
    Some(objects.join(&id[..2]).join(&id[2..4]).join(id))
}

/// Size of a version of a file, kept by Git LFS or not; none where there is no file.
pub(crate) fn size(data: &[u8]) -> Option<u64> {
    let own = (!data.is_empty()).then_some(data.len() as u64);
    pointed_size(data).or(own)
}

/// Size of a file of the work tree, without reading more than a pointer.
pub(crate) fn size_on_disk(file: &Path) -> Option<u64> {
    let size = file.metadata().ok()?.len();
    // The pointer itself is there when the file could not be downloaded.
    let pointed = (size <= MAX_POINTER).then(|| pointed_size(&std::fs::read(file).ok()?));
    Some(pointed.flatten().unwrap_or(size))
}

/// Whether some files of the repository are given to Git LFS.
pub(crate) fn is_used(repo: &gix::Repository) -> bool {
    let gives = |file: &Path| {
        let text = std::fs::read(file).unwrap_or_default();
        text.contains_str("filter=lfs")
    };
    let Some(root) = repo.workdir() else {
        return false;
    };
    if gives(&repo.common_dir().join("info/attributes")) || gives(&root.join(ATTRIBUTES)) {
        return true;
    }
    let Ok(index) = repo.index_or_empty() else {
        return false;
    };
    let mut files = index.entries().iter().map(|entry| entry.path(&index));
    files.any(|file| {
        file.ends_with(b"/.gitattributes")
            && gix::path::from_bstr(file).is_ok_and(|file| gives(&root.join(file)))
    })
}

/// Whether the attributes of a file give it to Git LFS.
pub(crate) fn keeps(attributes: &mut gix::AttributeStack<'_>, path: &BStr) -> bool {
    let mut found = attributes.selected_attribute_matches(["filter"]);
    let Ok(platform) = attributes.at_entry(path, None) else {
        return false;
    };
    platform.matching_attributes(&mut found);
    found
        .iter_selected()
        .any(|found| found.assignment.state.as_bstr() == Some(FILTER.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_says_the_size_of_its_file() {
        let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12345\n";
        assert_eq!(pointed_size(pointer.as_bytes()), Some(12345));
        assert_eq!(size(pointer.as_bytes()), Some(12345));
        for other in [
            "",
            "size 12\n",
            "version https://git-lfs.github.com/spec/v1\nsize x\n",
        ] {
            assert_eq!(pointed_size(other.as_bytes()), None, "{other}");
        }
        assert_eq!((size(b"abc"), size(b"")), (Some(3), None));
    }
}
