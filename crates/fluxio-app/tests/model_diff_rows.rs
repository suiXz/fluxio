use fluxio_app::model::diff_rows::{changed_words, pair_lines};
use fluxio_core::{DiffLine, LineEnding, LineKind};

const NONE: (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) = (Vec::new(), Vec::new());

fn line(kind: LineKind, content: &str) -> DiffLine {
    DiffLine {
        kind,
        old_line: None,
        new_line: None,
        content: content.to_owned(),
        ending: LineEnding::Lf,
    }
}

#[test]
fn context_lines_sit_on_both_sides() {
    let lines = [line(LineKind::Context, "a"), line(LineKind::Context, "b")];
    assert_eq!(
        pair_lines(&lines),
        vec![(Some(0), Some(0)), (Some(1), Some(1))]
    );
}

#[test]
fn removed_and_added_lines_of_a_block_face_each_other() {
    use LineKind::*;
    let lines = [
        line(Context, "a"),
        line(Removed, "b"),
        line(Removed, "c"),
        line(Removed, "d"),
        line(Added, "B"),
        line(Context, "e"),
        line(Added, "f"),
    ];
    assert_eq!(
        pair_lines(&lines),
        vec![
            (Some(0), Some(0)),
            (Some(1), Some(4)),
            (Some(2), None),
            (Some(3), None),
            (Some(5), Some(5)),
            (None, Some(6)),
        ]
    );
}

#[test]
fn only_the_changed_word_is_marked() {
    let (old, new) = changed_words("$format = 'd/m/Y';", "$format = 'Y-m-d';");
    assert_eq!(old, vec![11..16]);
    assert_eq!(new, vec![11..16]);
}

#[test]
fn identical_lines_have_no_changed_words() {
    assert_eq!(changed_words("same", "same"), NONE);
}

#[test]
fn lines_with_nothing_in_common_are_not_marked_word_by_word() {
    assert_eq!(changed_words("foo bar", "baz();"), NONE);
}

#[test]
fn an_added_word_is_marked_on_the_new_side_only() {
    let (old, new) = changed_words("let x = 1;", "let mut x = 1;");
    assert!(old.is_empty());
    assert_eq!(&"let mut x = 1;"[new[0].clone()], "mut ");
}

#[test]
fn ranges_fall_on_character_boundaries() {
    let (old, new) = changed_words("café crème", "café brûlée");
    let old_text = "café crème";
    let new_text = "café brûlée";
    assert_eq!(&old_text[old[0].clone()], "crème");
    assert_eq!(&new_text[new[0].clone()], "brûlée");
}

#[test]
fn very_long_lines_are_not_compared_word_by_word() {
    let old = "a ".repeat(2_000);
    let new = format!("{old}b");
    assert_eq!(changed_words(&old, &new), NONE);
}

#[test]
fn an_insertion_inside_a_word_marks_only_the_insertion() {
    let (old, new) = changed_words("a = x.x;", "a = x.y.x;");
    assert!(old.is_empty());
    assert_eq!(&"a = x.y.x;"[new[0].clone()], "y.");
}
