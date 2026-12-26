use std::collections::HashSet;

use fluxio_app::model::file_tree::{TreeRow, file_tree, is_inside};

/// One line for each row: its depth as spaces, `+` and `-` for a folded and an open folder.
fn drawn(paths: &[&str], folded: &[&str]) -> Vec<String> {
    let folded: HashSet<&str> = folded.iter().copied().collect();
    let line = |row: TreeRow| match row {
        TreeRow::Folder(folder) => {
            let sign = if folder.open { '-' } else { '+' };
            let space = " ".repeat(folder.depth);
            format!("{space}{sign}{} {}", folder.name, folder.count)
        }
        TreeRow::File { index, depth } => format!("{}{}", " ".repeat(depth), paths[index]),
    };
    file_tree(paths, &folded).into_iter().map(line).collect()
}

#[test]
fn folders_come_first_and_one_holding_only_another_shares_its_row() {
    let paths = [
        "README.md",
        "src/main.rs",
        "src/report/csv/columns.rs",
        "src/report/csv/export.rs",
        "docs/guide/export.md",
    ];
    assert_eq!(
        drawn(&paths, &[]),
        [
            "-docs/guide 1",
            " docs/guide/export.md",
            "-src 3",
            " -report/csv 2",
            "  src/report/csv/columns.rs",
            "  src/report/csv/export.rs",
            " src/main.rs",
            "README.md",
        ]
    );
}

#[test]
fn a_folded_folder_hides_its_files() {
    let paths = ["src/a/x", "src/a/y", "src/b", "z"];
    assert_eq!(
        drawn(&paths, &["src/a"]),
        ["-src 3", " +a 2", " src/b", "z"]
    );
    assert_eq!(drawn(&paths, &["src", "src/a"]), ["+src 3", "z"]);
}

#[test]
fn names_that_start_alike_are_not_in_the_same_folder() {
    let paths = ["src-old/a", "src.txt", "src/a", "src/é/b", "srcs"];
    assert_eq!(
        drawn(&paths, &[]),
        [
            "-src 2",
            " -é 1",
            "  src/é/b",
            " src/a",
            "-src-old 1",
            " src-old/a",
            "src.txt",
            "srcs"
        ]
    );
    assert!(is_inside("src/a", "src"));
    assert!(!is_inside("src-old/a", "src"));
}

#[test]
fn no_file_makes_no_row() {
    assert!(drawn(&[], &[]).is_empty());
}
