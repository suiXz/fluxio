use fluxio_app::model::conflict_list::{Change, ConflictList, Row, RowState, stage_of};
use fluxio_app::model::merge_result::Side;
use fluxio_core::{ConflictFile, ConflictShape, SideLabel};
use fluxio_git::actions::GitStage;
use fluxio_git::three_way::three_way;
use fluxio_git::unresolve::{Outcome, Resolved};

fn file(path: &str, shape: ConflictShape, versions: [Option<&str>; 3]) -> ConflictFile {
    ConflictFile {
        path: path.into(),
        left: SideLabel::default(),
        right: SideLabel::default(),
        left_is_ours: true,
        shape,
        versions: versions.map(|id| id.map(str::to_owned)),
    }
}

/// Two conflicts, the first one simple.
fn text(path: &str) -> Row {
    let base = "let a = one(two);\nsame\nx\n";
    let ours = "let b = one(two);\nsame\ny\n";
    let theirs = "let a = one(three);\nsame\nz\n";
    let shape = ConflictShape::Text(three_way(base, ours, theirs));
    Row::new(&file(path, shape, [Some("1"), Some("2"), Some("3")]), false)
}

fn resolved(path: &str, outcome: Outcome) -> Row {
    let path = path.to_owned();
    Row::resolved(Resolved { path, outcome }, true)
}

fn list(rows: Vec<Row>) -> ConflictList {
    let mut list = ConflictList::default();
    list.read_again(rows);
    list
}

fn chosen(list: &ConflictList) -> Vec<&str> {
    list.chosen().iter().map(|row| row.path.as_str()).collect()
}

#[test]
fn a_row_counts_its_conflicts_and_the_simple_ones() {
    let state = RowState::Text {
        conflicts: 2,
        simple: 1,
    };
    assert_eq!(text("a").state, state);
}

#[test]
fn a_row_says_what_each_side_did_even_when_a_rebase_swaps_them() {
    let deleted = ConflictShape::Deleted { by_left: false };
    let mut gone = file("a", deleted, [Some("1"), Some("2"), None]);
    let row = Row::new(&gone, false);
    assert_eq!(row.changes, Some([Change::Modified, Change::Deleted]));
    assert!(row.is_deleted_by(Side::Right) && !row.is_deleted_by(Side::Left));
    gone.left_is_ours = false;
    let row = Row::new(&gone, false);
    assert_eq!(row.changes, Some([Change::Deleted, Change::Modified]));
    let both_new = file("a", ConflictShape::Binary, [None, Some("2"), Some("3")]);
    let changes = Row::new(&both_new, false).changes;
    assert_eq!(changes, Some([Change::Added, Change::Added]));
}

#[test]
fn a_side_is_not_always_the_same_version_for_git() {
    assert_eq!(stage_of(Side::Left, true), GitStage::Ours);
    assert_eq!(stage_of(Side::Left, false), GitStage::Theirs);
    let kept = |left_is_ours| {
        let file = Resolved {
            path: "a".into(),
            outcome: Outcome::Kept(GitStage::Ours),
        };
        Row::resolved(file, left_is_ours).state
    };
    assert_eq!(kept(true), RowState::Taken(Side::Left));
    assert_eq!(kept(false), RowState::Taken(Side::Right));
}

#[test]
fn the_wand_prepares_every_file_until_it_is_resolved() {
    let mut list = list(vec![text("b"), text("a"), resolved("c", Outcome::Own)]);
    assert_eq!(list.simple_count(), 2);
    list.prepare_simple();
    assert_eq!(list.simple_count(), 0);
    assert!(list.is_prepared("a") && list.is_prepared("b"));
    list.read_again(vec![resolved("a", Outcome::Own), text("b")]);
    assert!(!list.is_prepared("a") && list.is_prepared("b"));
    // Put back in conflict: it starts again.
    list.read_again(vec![text("a"), text("b")]);
    assert_eq!(list.simple_count(), 1);
}

#[test]
fn only_files_left_to_resolve_are_chosen() {
    let rows = vec![
        text("a"),
        resolved("b", Outcome::Deleted),
        text("c"),
        text("d"),
    ];
    let mut list = list(rows);
    list.choose("b");
    assert!(chosen(&list).is_empty());
    list.choose("a");
    list.extend_to("d");
    assert_eq!(chosen(&list), ["a", "c", "d"]);
    list.toggle("c");
    assert_eq!(chosen(&list), ["a", "d"]);
    list.read_again(vec![resolved("a", Outcome::Own), text("d")]);
    assert_eq!(chosen(&list), ["d"]);
}

#[test]
fn a_submodule_takes_its_side_alone() {
    let module = file(
        "lib",
        ConflictShape::Binary,
        [Some("1"), Some("2"), Some("3")],
    );
    let module = Row::new(&module, true);
    let commits = [Some("2".to_owned()), Some("3".to_owned())];
    assert_eq!(module.commits, Some(commits));
    let mut list = list(vec![text("a"), module]);
    list.choose("a");
    list.toggle("lib");
    assert_eq!(chosen(&list), ["a"]);
}
