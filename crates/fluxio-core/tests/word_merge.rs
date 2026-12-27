use fluxio_core::{WordMerge, changed_words, merge_words};
use proptest::prelude::*;

fn merged(base: &str, left: &str, right: &str) -> Option<String> {
    let (one, other) = (
        merge_words(base, left, right),
        merge_words(base, right, left),
    );
    // The order of the sides never matters.
    assert_eq!(one, other);
    one.map(|merge| merge.text)
}

#[test]
fn changes_of_different_words_come_together() {
    let merge = merge_words(
        "    writeln!(out, \"date,total\");\n",
        "    writeln!(out, \"date,total,status\");\n",
        "    writeln!(out, \"date,total\")?;\n",
    );
    let WordMerge { text, added } = merge.unwrap();
    assert_eq!(text, "    writeln!(out, \"date,total,status\")?;\n");
    let added: Vec<_> = added.into_iter().map(|range| &text[range]).collect();
    assert_eq!(added, [",status", "?"]);
}

#[test]
fn changes_on_different_lines_of_a_block_come_together() {
    let text = merged(
        "for row in &report.rows {\n    write(row, out);\n",
        "for row in &report.rows {\n    write(row, options, out);\n",
        "for row in report.sorted() {\n    write(row, out);\n",
    );
    let expected = "for row in report.sorted() {\n    write(row, options, out);\n";
    assert_eq!(text.as_deref(), Some(expected));
}

#[test]
fn the_same_word_changed_twice_is_left_to_the_user() {
    assert_eq!(merged("let a = 1;\n", "let a = 2;\n", "let a = 3;\n"), None);
    assert_eq!(merged("a b c\n", "a X c\n", "a c\n"), None);
}

#[test]
fn changes_that_touch_are_left_to_the_user() {
    assert_eq!(merged("a+b\n", "x+b\n", "a-b\n"), None);
    assert_eq!(merged("f(a)\n", "f(a, one)\n", "f(a, two)\n"), None);
}

#[test]
fn a_number_or_a_version_is_never_mixed() {
    assert_eq!(merged("rack 23.1\n", "rack 24.0\n", "rack 24.1\n"), None);
    assert_eq!(merged("v1.2.3\n", "v1.3.3\n", "v1.2.4\n"), None);
}

#[test]
fn the_same_name_added_in_two_places_is_left_to_the_user() {
    let base = "import cookies, parse\n";
    let (end, middle) = (
        "import cookies, parse, is_py3\n",
        "import cookies, is_py3, parse\n",
    );
    assert_eq!(merged(base, end, middle), None);
}

#[test]
fn the_same_change_on_both_sides_is_made_once() {
    let text = merged("rack 1.0 # a\n", "rack 2.0 # a\n", "rack 2.0 # b\n");
    assert_eq!(text.as_deref(), Some("rack 2.0 # b\n"));
}

#[test]
fn without_an_original_there_is_nothing_to_go_by() {
    assert_eq!(merged("", "a\n", "b\n"), None);
    assert_eq!(merged("\n", "a\n", "b\n"), None);
}

#[test]
fn too_much_text_is_left_to_the_user() {
    let long = |word: &str| format!("{word} ").repeat(1_500);
    assert_eq!(merged(&long("a"), &long("b"), &long("c")), None);
    assert_eq!(changed_words(&long("a"), &long("b")), []);
}

#[test]
fn the_words_a_side_changed_are_found_in_it() {
    let side = "const É: char = ';';";
    let found = changed_words("const É: char = ',';", side);
    let found: Vec<_> = found.into_iter().map(|range| &side[range]).collect();
    assert_eq!(found, [";"]);
    assert_eq!(changed_words("a b", "a"), []);
}

proptest! {
    #[test]
    fn a_side_that_changes_nothing_leaves_the_other(base in "[ab ,.1\\n]{0,24}", side in "[abé ,.1\\n]{0,24}") {
        if let Some(merge) = merge_words(&base, &side, &base) {
            prop_assert_eq!(&merge.text, &side);
        } else {
            prop_assert!(base.trim().is_empty());
        }
    }

    #[test]
    fn what_is_added_is_always_on_a_side(base in "[ab ,.1\\n]{0,24}", left in "[cd ,.1\\n]{0,24}", right in "[ef ,.1\\n]{0,24}") {
        if let Some(merge) = merge_words(&base, &left, &right) {
            for range in merge.added {
                let added = &merge.text[range];
                prop_assert!(left.contains(added) || right.contains(added));
            }
        }
    }
}
