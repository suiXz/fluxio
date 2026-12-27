//! Reading and writing a file while it is edited.

use std::path::PathBuf;

use fluxio_git::edit_file::{
    ChangedLines, EditedFile, MAX_EDITED_BYTES, NotEditable, changed_lines, replace_file,
};

fn file(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, bytes).unwrap();
    (dir, file)
}

fn encoded(before: &str, after: &str) -> String {
    let file = EditedFile::new(before.as_bytes()).unwrap();
    String::from_utf8(file.encode(after)).unwrap()
}

#[test]
fn a_file_saved_as_it_was_does_not_change() {
    for text in [
        "",
        "a",
        "a\nb\n",
        "a\r\nb\r\n",
        "a\r\nb",
        "a\r\nb\nc\r\n",
        "a\nb\r\nc",
        "\u{feff}é\r\n",
        "old mac\rline\n",
    ] {
        let read = EditedFile::new(text.as_bytes()).unwrap();
        assert!(!read.text.contains("\r\n"));
        assert_eq!(encoded(text, &read.text), text);
    }
}

#[test]
fn new_lines_end_like_the_file() {
    assert_eq!(encoded("a\r\n", "a\nb\n"), "a\r\nb\r\n");
    assert_eq!(encoded("a\n", "a\nb\n"), "a\nb\n");
    // Text pasted from Windows.
    assert_eq!(encoded("a\n", "a\r\nb\r\n"), "a\nb\n");
}

#[test]
fn the_other_lines_keep_their_own_ending() {
    let before = "1\r\n2\n3\r\n4\n";
    assert_eq!(encoded(before, "1\n2\nx\n3\n4\n"), "1\r\n2\nx\n3\r\n4\n");
    assert_eq!(encoded(before, "0\n1\n2\n3\n4\n"), "0\r\n1\r\n2\n3\r\n4\n");
    assert_eq!(encoded(before, "1\n2\nthree\n4\n"), "1\r\n2\nthree\r\n4\n");
    assert_eq!(encoded(before, "3\n4\n"), "3\r\n4\n");
    assert_eq!(encoded(before, "1\n2\n3\n4\n5"), "1\r\n2\n3\r\n4\n5");
}

#[test]
fn what_is_not_a_small_utf8_text_is_refused() {
    let (_dir, binary) = file(b"a\0b");
    assert_eq!(EditedFile::read(&binary), Err(NotEditable::Binary));
    let (_dir, latin) = file(b"caf\xe9\n");
    assert_eq!(EditedFile::read(&latin), Err(NotEditable::OtherEncoding));
    let size = MAX_EDITED_BYTES + 1;
    let (_dir, large) = file(&vec![b'a'; size as usize]);
    assert_eq!(EditedFile::read(&large), Err(NotEditable::TooLarge(size)));
    let (dir, _) = file(b"a");
    let missing = dir.path().join("b.txt");
    for place in [dir.path(), &missing] {
        assert_eq!(EditedFile::read(place), Err(NotEditable::Missing));
    }
}

#[test]
fn a_saved_file_takes_the_place_of_the_old_one_alone() {
    let (dir, file) = file(b"a\n");
    replace_file(&file, "é\n".as_bytes()).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), "é\n".as_bytes());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_read_only_file_is_not_written() {
    let (_dir, file) = file(b"a\n");
    let rights = std::fs::metadata(&file).unwrap().permissions();
    let mut locked = rights.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&file, locked).unwrap();
    assert!(replace_file(&file, b"b\n").is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"a\n");
    std::fs::set_permissions(&file, rights).unwrap();
}

#[cfg(unix)]
#[test]
fn a_script_stays_executable_and_a_link_is_left_alone() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (dir, file) = file(b"a\n");
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o750)).unwrap();
    replace_file(&file, b"b\n").unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o750);
    let link = dir.path().join("link");
    symlink(&file, &link).unwrap();
    assert_eq!(EditedFile::read(&link), Err(NotEditable::Link));
    assert!(replace_file(&link, b"c\n").is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"b\n");
}

#[test]
fn changed_lines_are_told_by_their_place() {
    let changes = changed_lines(&["a", "b", "c", "d"], &["a", "x", "c", "d", "e"]);
    let change = |old, new| ChangedLines { old, new };
    assert_eq!(changes, [change(1..2, 1..2), change(4..4, 4..5)]);
}
