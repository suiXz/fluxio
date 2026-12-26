//! The folders ticked to stay on the disk.

use fluxio_app::model::folder_choice::{FolderChoice, Mark};
use fluxio_core::OnDisk;

const FILES: [&str; 8] = [
    "app-old/x",
    "app/main",
    "design/list",
    "design/photos/a",
    "design/photos/raw/b",
    "design/videos/c",
    "docs/read",
    "root",
];

fn owned(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn choice(on_disk: Option<&[&str]>) -> FolderChoice {
    let on_disk = on_disk.map(|folders| OnDisk::Folders(owned(folders)));
    let ignored = owned(&["app/.env", "design/photos/cache/", "out/"]);
    FolderChoice::new(owned(&FILES), ignored, on_disk.as_ref())
}

fn rows(choice: &FolderChoice) -> Vec<&str> {
    choice.rows().map(|row| row.path.as_str()).collect()
}

#[test]
fn folders_are_listed_with_their_files_and_unfold() {
    let mut choice = choice(None);
    assert_eq!(rows(&choice), ["app", "app-old", "design", "docs"]);
    let counts: Vec<_> = choice.rows().map(|r| (r.files, r.has_folders)).collect();
    assert_eq!(counts, [(1, false), (1, false), (4, true), (1, false)]);
    choice.fold_or_unfold("design");
    let shown = [
        "app",
        "app-old",
        "design",
        "design/photos",
        "design/videos",
        "docs",
    ];
    assert_eq!(rows(&choice), shown);
    choice.fold_or_unfold("design");
    assert_eq!(rows(&choice).len(), 4);
}

#[test]
fn everything_is_ticked_at_first_and_nothing_has_changed() {
    let choice = choice(None);
    assert_eq!(choice.mark("design/photos/raw"), Mark::On);
    assert_eq!(choice.count(), FILES.len());
    assert_eq!(choice.result(), None);
    assert!(!choice.has_changed());
}

#[test]
fn unticking_a_folder_in_a_ticked_one_keeps_the_others() {
    let mut choice = choice(None);
    choice.toggle("design/photos/raw");
    // Only the files right in `photos` could stay, which git cannot do without another folder.
    assert_eq!(choice.mark("design/photos"), Mark::Off);
    assert_eq!(choice.mark("design"), Mark::Partly);
    let chosen = owned(&["app", "app-old", "design/videos", "docs"]);
    assert_eq!(choice.result(), Some(chosen));
    assert_eq!(choice.count(), 6);
    choice.toggle("design/photos");
    assert_eq!(choice.mark("design"), Mark::On);
    assert_eq!(choice.result(), None);
    assert!(!choice.has_changed());
}

#[test]
fn a_folder_ticked_in_part_opens_and_a_click_ticks_it_whole() {
    let mut choice = choice(Some(&["design/photos/raw"]));
    let shown = [
        "app",
        "app-old",
        "design",
        "design/photos",
        "design/photos/raw",
        "design/videos",
        "docs",
    ];
    assert_eq!(rows(&choice), shown);
    assert_eq!(choice.mark("design/photos"), Mark::Partly);
    assert_eq!(choice.mark("docs"), Mark::Off);
    choice.toggle("design");
    assert_eq!(choice.result(), Some(owned(&["design"])));
    choice.toggle("design");
    assert_eq!(choice.result(), Some(Vec::new()));
    assert_eq!(choice.count(), 1);
}

#[test]
fn changed_files_hold_the_folders_they_would_leave_with() {
    let choice = choice(None);
    let changed = ["design/photos/a", "root"];
    assert_eq!(choice.held_by("design", &changed), 1);
    assert_eq!(choice.held_by("design/photos", &changed), 1);
    // `photos` leaves with the only folder it holds.
    assert_eq!(choice.held_by("design/photos/raw", &changed), 1);
    assert_eq!(choice.held_by("design/videos", &changed), 0);
    assert_eq!(choice.held_by("app", &changed), 0);
}

#[test]
fn ignored_files_that_leave_are_told() {
    let mut choice = choice(None);
    assert_eq!(choice.ignored_lost(), [""; 0]);
    choice.toggle("design/photos");
    assert_eq!(choice.ignored_lost(), ["design/photos/cache/"]);
    choice.toggle("app");
    assert_eq!(choice.ignored_lost(), ["app/.env", "design/photos/cache/"]);
    assert_eq!(choice.loses(&["app/main", "docs/read"]), 1);
}

#[test]
fn a_folder_that_this_commit_lacks_stays_chosen() {
    let mut choice = choice(Some(&["docs", "gone"]));
    choice.toggle("app");
    assert_eq!(choice.result(), Some(owned(&["app", "docs", "gone"])));
}

#[test]
fn patterns_are_replaced_by_the_ticked_folders() {
    let choice = FolderChoice::new(owned(&FILES), Vec::new(), Some(&OnDisk::Patterns));
    assert!(choice.by_patterns && choice.has_changed());
    assert_eq!(choice.result(), None);
}
