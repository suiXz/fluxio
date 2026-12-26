use fluxio_app::model::file_selection::FileSelection;
use fluxio_core::ChangeArea::{Staged, Unstaged};
use fluxio_core::{ChangeStatus, FileChange};

fn files(names: &[&str]) -> Vec<FileChange> {
    let file = |name: &&str| {
        let conflict = name.starts_with('!');
        FileChange {
            path: (*name).to_owned(),
            old_path: None,
            status: match conflict {
                true => ChangeStatus::Conflicted,
                false => ChangeStatus::Modified,
            },
            additions: 1,
            deletions: 0,
            is_binary: false,
            lfs: None,
            is_missing: false,
        }
    };
    names.iter().map(file).collect()
}

fn chosen(selection: &FileSelection, files: &[FileChange]) -> String {
    let area = selection.area().unwrap_or(Unstaged);
    let files = files
        .iter()
        .filter(|file| selection.holds(area, &file.path));
    files.map(|file| file.path.as_str()).collect()
}

#[test]
fn files_are_added_and_taken_out_one_by_one() {
    let files = files(&["a", "b", "c"]);
    let mut selection = FileSelection::default();
    selection.toggle(Unstaged, &files, 0);
    selection.toggle(Unstaged, &files, 2);
    assert_eq!(chosen(&selection, &files), "ac");
    selection.toggle(Unstaged, &files, 0);
    assert_eq!(chosen(&selection, &files), "c");
    selection.toggle(Unstaged, &files, 2);
    assert_eq!(chosen(&selection, &files), "c", "one file stays chosen");
}

#[test]
fn a_range_starts_from_the_last_file_chosen_by_itself() {
    let files = files(&["a", "b", "c", "d", "e"]);
    let mut selection = FileSelection::default();
    selection.extend_to(Unstaged, &files, 2);
    assert_eq!(chosen(&selection, &files), "c", "nothing to start from");
    selection.extend_to(Unstaged, &files, 4);
    assert_eq!(chosen(&selection, &files), "cde");
    selection.extend_to(Unstaged, &files, 0);
    assert_eq!(chosen(&selection, &files), "abc");
}

#[test]
fn arrows_extend_the_range_then_take_it_back() {
    let files = files(&["a", "b", "!", "c"]);
    let mut selection = FileSelection::default();
    assert_eq!(selection.step(&files, true), None);
    selection.choose(Unstaged, "b");
    // The file in conflict is passed over.
    assert_eq!(selection.step(&files, true).as_deref(), Some("c"));
    assert_eq!(chosen(&selection, &files), "bc");
    assert_eq!(selection.step(&files, true), None);
    assert_eq!(selection.step(&files, false).as_deref(), Some("b"));
    assert_eq!(chosen(&selection, &files), "b");
    assert_eq!(selection.step(&files, false).as_deref(), Some("a"));
    assert_eq!(chosen(&selection, &files), "ab");
}

#[test]
fn a_selection_stays_in_one_group() {
    let files = files(&["a", "b"]);
    let mut selection = FileSelection::default();
    selection.choose(Unstaged, "a");
    selection.toggle(Staged, &files, 1);
    assert_eq!(selection.area(), Some(Staged));
    assert_eq!((selection.count(Unstaged), selection.count(Staged)), (0, 1));
    selection.extend_to(Unstaged, &files, 0);
    assert_eq!((selection.count(Unstaged), selection.count(Staged)), (1, 0));
}

#[test]
fn a_file_in_conflict_is_only_chosen_alone() {
    let files = files(&["a", "!", "b"]);
    let mut selection = FileSelection::default();
    selection.choose(Unstaged, "a");
    selection.extend_to(Unstaged, &files, 2);
    assert_eq!(chosen(&selection, &files), "ab");
    selection.toggle(Unstaged, &files, 1);
    assert_eq!(chosen(&selection, &files), "!");
    selection.toggle(Unstaged, &files, 2);
    assert_eq!(chosen(&selection, &files), "b");
}

#[test]
fn files_that_leave_the_group_are_forgotten() {
    let before = files(&["a", "b", "c"]);
    let mut selection = FileSelection::default();
    selection.choose(Unstaged, "a");
    selection.extend_to(Unstaged, &before, 2);
    let after = files(&["b"]);
    selection.retain(&after);
    assert_eq!(chosen(&selection, &after), "b");
    selection.retain(&[]);
    assert_eq!(selection.area(), None);
}
