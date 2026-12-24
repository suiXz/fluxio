use fluxio_app::model::text_selection::{Pane, TextPoint, TextSelection, Unit};

/// Rows as a diff has them: a hunk header has no text.
const ROWS: [Option<&str>; 5] = [
    None,
    Some("fn main() {"),
    Some("    let été = 1;"),
    Some(""),
    Some("}"),
];

fn select(unit: Unit, from: (usize, usize), to: (usize, usize)) -> TextSelection {
    let line = |row: usize| ROWS[row].unwrap_or_default();
    let point = |(row, offset)| TextPoint::new(row, offset);
    let mut selection = TextSelection::start(Pane::Unified, point(from), unit, line(from.0));
    selection.extend(point(to), line(to.0));
    selection
}

fn text(selection: &TextSelection) -> String {
    selection.text(|row| ROWS[row])
}

#[test]
fn a_part_of_a_line_is_copied() {
    assert_eq!(text(&select(Unit::Character, (1, 3), (1, 7))), "main");
}

#[test]
fn dragging_up_selects_the_same_text_as_dragging_down() {
    let down = select(Unit::Character, (1, 3), (2, 7));
    let up = select(Unit::Character, (2, 7), (1, 3));
    assert_eq!(text(&down), "main() {\n    let");
    assert_eq!(text(&up), text(&down));
}

#[test]
fn indentation_and_blank_lines_are_kept_and_headers_left_out() {
    let selection = select(Unit::Character, (0, 0), (4, 1));
    assert_eq!(text(&selection), "fn main() {\n    let été = 1;\n\n}");
}

#[test]
fn a_click_alone_selects_nothing() {
    let selection = select(Unit::Character, (1, 3), (1, 3));
    assert!(selection.is_empty());
    assert_eq!(selection.on_row(1, 11), None);
}

#[test]
fn two_clicks_take_a_word_and_extend_word_by_word() {
    assert_eq!(text(&select(Unit::Word, (2, 10), (2, 10))), "été");
    assert_eq!(text(&select(Unit::Word, (1, 4), (1, 0))), "fn main");
    assert_eq!(text(&select(Unit::Word, (1, 7), (1, 7))), "(");
    assert_eq!(text(&select(Unit::Word, (1, 11), (1, 11))), "{");
    assert_eq!(text(&select(Unit::Word, (3, 0), (3, 0))), "");
}

#[test]
fn three_clicks_take_lines() {
    assert_eq!(text(&select(Unit::Line, (1, 4), (1, 4))), "fn main() {");
    let two = select(Unit::Line, (2, 4), (1, 9));
    assert_eq!(text(&two), "fn main() {\n    let été = 1;");
    assert_eq!(Unit::of_clicks(4), Unit::Line);
}

#[test]
fn rows_know_which_part_of_them_is_selected() {
    let selection = select(Unit::Character, (1, 3), (4, 1));
    assert_eq!(selection.on_row(0, 0), None);
    assert_eq!(selection.on_row(1, 11), Some(3..11));
    assert_eq!(selection.on_row(3, 0), Some(0..0));
    assert_eq!(selection.on_row(4, 1), Some(0..1));
}

#[test]
fn everything_goes_to_the_end_of_the_last_row() {
    let all = TextSelection::all(Pane::New, 4, "}");
    assert_eq!(all.pane(), Pane::New);
    assert_eq!(text(&all), "fn main() {\n    let été = 1;\n\n}");
}
