use fluxio_app::model::merge_result::{BlockState, Edit, MergeResult, Side};
use fluxio_git::three_way::three_way;

/// Two conflicts around a change only the right side made.
fn sample() -> fluxio_core::ThreeWay {
    three_way("a\nb\nc\nd\ne\n", "a\nB1\nc\nd\ne\n", "a\nB2\nc\nD\ne2\n")
}

#[test]
fn the_result_starts_with_every_change_that_does_not_conflict() {
    let three = three_way(
        "a\nb\nc\nx\nd\ne\n",
        "A\nb\nc\nx\nd1\ne\n",
        "a\nb\nC\nx\nd2\ne\n",
    );
    let result = MergeResult::new(&three);
    // A and C taken from their side, the conflict on d shows the original line.
    assert_eq!(result.text(), "A\nb\nC\nx\nd\ne\n");
    assert_eq!(result.blocks().len(), 1);
    assert_eq!(&result.text()[result.blocks()[0].range.clone()], "d\n");
    assert_eq!(result.blocks()[0].state, BlockState::Open);
}

#[test]
fn an_arrow_replaces_the_block_and_moves_the_next_ones() {
    let three = three_way("a\nb\nc\nd\n", "a\nB1\nc\nD1\n", "a\nB2\nc\nD2 longer\n");
    let mut result = MergeResult::new(&three);
    assert_eq!(result.blocks().len(), 2);
    let edit = result.take(0, Side::Right, &three);
    assert_eq!((edit.range, edit.text.as_str()), (2..4, "B2\n"));
    assert_eq!(result.text(), "a\nB2\nc\nd\n");
    let edit = result.take(1, Side::Right, &three);
    assert_eq!(edit.range, 7..9);
    assert_eq!(result.text(), "a\nB2\nc\nD2 longer\n");
    assert_eq!(
        &result.text()[result.blocks()[1].range.clone()],
        "D2 longer\n"
    );
    assert_eq!(result.blocks()[1].state, BlockState::Taken(Side::Right));
}

#[test]
fn both_sides_in_either_order() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    result.take_both(0, Side::Left, &three);
    assert!(
        result.text().starts_with("a\nB1\nB2\nc\n"),
        "{}",
        result.text()
    );
    result.take_both(0, Side::Right, &three);
    assert!(
        result.text().starts_with("a\nB2\nB1\nc\n"),
        "{}",
        result.text()
    );
    assert_eq!(result.blocks()[0].state, BlockState::Both(Side::Right));
}

/// Applies a typed edit to the model, as the editor reports it.
fn type_in(result: &mut MergeResult, range: std::ops::Range<usize>, text: &str) {
    let mut after = result.text().to_owned();
    after.replace_range(range.clone(), text);
    result.edited(range.start, range.end, range.start + text.len(), &after);
}

#[test]
fn typing_inside_a_block_marks_it_edited() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    let block = result.blocks()[0].range.clone();
    type_in(&mut result, block.start + 1..block.start + 1, "x");
    assert_eq!(result.blocks()[0].state, BlockState::Edited);
    assert_eq!(result.blocks()[0].range, block.start..block.end + 1);
    assert_eq!(&result.text()[result.blocks()[0].range.clone()], "bx\n");
}

#[test]
fn typing_elsewhere_only_moves_the_blocks_after() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    let blocks: Vec<_> = result.blocks().iter().map(|b| b.range.clone()).collect();
    type_in(&mut result, 0..0, "top\n");
    for (block, before) in result.blocks().iter().zip(&blocks) {
        assert_eq!(block.range, before.start + 4..before.end + 4);
        assert_eq!(block.state, BlockState::Open);
    }
    let end = result.text().len();
    type_in(&mut result, end..end, "bottom\n");
    assert_eq!(
        result.blocks()[0].range,
        blocks[0].start + 4..blocks[0].end + 4
    );
}

#[test]
fn typing_at_the_edge_of_a_block_stays_outside() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    let block = result.blocks()[0].range.clone();
    type_in(&mut result, block.start..block.start, "new\n");
    assert_eq!(result.blocks()[0].state, BlockState::Open);
    assert_eq!(result.blocks()[0].range, block.start + 4..block.end + 4);
}

#[test]
fn typing_in_an_empty_block_edits_it() {
    let three = three_way("a\n", "a\nx\n", "a\ny\n");
    let mut result = MergeResult::new(&three);
    let block = result.blocks()[0].range.clone();
    assert!(block.is_empty());
    type_in(&mut result, block.start..block.start, "z\n");
    assert_eq!(result.blocks()[0].state, BlockState::Edited);
    assert_eq!(&result.text()[result.blocks()[0].range.clone()], "z\n");
}

#[test]
fn deleting_across_two_blocks_edits_both() {
    let three = three_way("a\nb\nc\nd\n", "a\nB1\nc\nD1\n", "a\nB2\nc\nD2\n");
    let mut result = MergeResult::new(&three);
    let (first, second) = (
        result.blocks()[0].range.clone(),
        result.blocks()[1].range.clone(),
    );
    type_in(&mut result, first.start..second.end, "");
    assert!(
        result
            .blocks()
            .iter()
            .all(|b| b.state == BlockState::Edited)
    );
    assert_eq!(result.text(), "a\n");
}

#[test]
fn the_file_is_complete_once_no_block_is_open() {
    let three = three_way("a\nb\nc\nd\n", "a\nB1\nc\nD1\n", "a\nB2\nc\nD2\n");
    let mut result = MergeResult::new(&three);
    assert!(!result.is_complete());
    assert_eq!(result.open_count(), 2);
    result.take(0, Side::Left, &three);
    let second = result.blocks()[1].range.clone();
    type_in(&mut result, second.start..second.end, "both\n");
    assert!(result.is_complete());
    assert_eq!(result.text(), "a\nB1\nc\nboth\n");
}

#[test]
fn a_composed_character_only_edits_its_block() {
    // A dead key reports the whole text as replaced: only the real change counts.
    let three = sample();
    let mut result = MergeResult::new(&three);
    let block = result.blocks()[0].range.clone();
    let mut after = result.text().to_owned();
    after.insert(block.start + 1, 'ê');
    let old_len = result.text().len();
    result.edited(0, old_len, after.len(), &after);
    assert_eq!(result.blocks()[0].state, BlockState::Edited);
    assert_eq!(&result.text()[result.blocks()[0].range.clone()], "bê\n");
}

#[test]
fn a_composed_character_elsewhere_edits_nothing() {
    let three = three_way("a\nb\nc\nd\n", "a\nB1\nc\nd\n", "a\nB2\nc\nd\n");
    let mut result = MergeResult::new(&three);
    let mut after = result.text().to_owned();
    after.insert(after.len() - 1, 'ô');
    let old_len = result.text().len();
    result.edited(0, old_len, after.len(), &after);
    assert_eq!(result.blocks()[0].state, BlockState::Open);
}

#[test]
fn an_edit_across_two_blocks_keeps_them_apart() {
    let three = three_way("a\nb\nc\nd\n", "a\nB1\nc\nD1\n", "a\nB2\nc\nD2\n");
    let mut result = MergeResult::new(&three);
    let (first, second) = (
        result.blocks()[0].range.clone(),
        result.blocks()[1].range.clone(),
    );
    type_in(&mut result, first.start..second.end, "x");
    let [a, b] = [&result.blocks()[0].range, &result.blocks()[1].range];
    assert!(a.end <= b.start, "{a:?} {b:?}");
    result.take(1, Side::Right, &three);
    assert_eq!(result.text(), "a\nxD2\n");
    assert_eq!(&result.text()[result.blocks()[0].range.clone()], "x");
}

#[test]
fn both_sides_without_a_final_newline_stay_on_their_lines() {
    let three = three_way("a\nb", "a\nmine", "a\ntheirs");
    let mut result = MergeResult::new(&three);
    result.take_both(0, Side::Left, &three);
    assert_eq!(result.text(), "a\nmine\ntheirs");
}

#[test]
fn undoing_an_arrow_opens_the_block_again() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    let original = result.text()[result.blocks()[0].range.clone()].to_owned();
    result.take(0, Side::Right, &three);
    // ⌘Z puts the lines back as they were.
    let block = result.blocks()[0].range.clone();
    type_in(&mut result, block, &original);
    assert_eq!(result.blocks()[0].state, BlockState::Open);
    assert_eq!(result.open_count(), 1);
}

#[test]
fn undoing_typing_returns_to_the_choice_before() {
    let three = sample();
    let mut result = MergeResult::new(&three);
    result.take(0, Side::Left, &three);
    let block = result.blocks()[0].range.clone();
    type_in(&mut result, block.start + 1..block.start + 1, "z");
    assert_eq!(result.blocks()[0].state, BlockState::Edited);
    type_in(&mut result, block.start + 1..block.start + 2, "");
    assert_eq!(result.blocks()[0].state, BlockState::Taken(Side::Left));
}

/// Two conflicts, and between them a change of each side alone.
fn mixed() -> fluxio_core::ThreeWay {
    three_way(
        "a\nb\nc\nd\ne\nf\ng\nh\n",
        "a\nB1\nc\nD mine\ne\nf\ng\nH1\n",
        "a\nB2\nc\nd\ne\nF theirs\ng\nH2\n",
    )
}

/// Applies an edit as the editor does, and tells whether it gives the text of the result.
fn applied(before: &str, edit: &Edit) -> String {
    let mut text = before.to_owned();
    text.replace_range(edit.range.clone(), &edit.text);
    text
}

#[test]
fn a_side_taken_for_the_open_conflicts_keeps_the_rest() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    result.take(0, Side::Right, &three);
    let before = result.text().to_owned();
    let edit = result.take_open(Side::Left, &three).unwrap();
    // The choice already made stays, and so does the change only the right side made.
    assert_eq!(result.text(), "a\nB2\nc\nD mine\ne\nF theirs\ng\nH1\n");
    assert_eq!(applied(&before, &edit), result.text());
    let states: Vec<_> = result.blocks().iter().map(|b| b.state).collect();
    assert_eq!(
        states,
        [
            BlockState::Taken(Side::Right),
            BlockState::Taken(Side::Left)
        ]
    );
    assert_eq!(result.take_open(Side::Right, &three), None);
}

#[test]
fn a_whole_file_drops_every_change_of_the_other_side() {
    let three = mixed();
    for (side, lines) in [(Side::Left, &three.ours), (Side::Right, &three.theirs)] {
        let mut result = MergeResult::new(&three);
        let before = result.text().to_owned();
        let edit = result.take_file(side, &three).unwrap();
        assert_eq!(result.text(), lines.concat());
        assert_eq!(applied(&before, &edit), result.text());
        assert!(result.is_complete());
        let last = result.blocks()[1].range.clone();
        assert_eq!(&result.text()[last], lines.last().unwrap());
        // An arrow still finds its block.
        result.take(0, side.other(), &three);
        assert!(
            result
                .text()
                .contains(if side == Side::Left { "B2" } else { "B1" })
        );
    }
}

#[test]
fn one_undo_takes_a_whole_gesture_back_and_redo_makes_it_again() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    result.take(1, Side::Right, &three);
    let (before, states) = (result.text().to_owned(), result.blocks().to_vec());
    let edit = result.take_file(Side::Left, &three).unwrap();
    let (after, taken) = (result.text().to_owned(), result.blocks().to_vec());
    let (start, new_end) = (edit.range.start, edit.range.start + edit.text.len());
    result.edited(start, new_end, edit.range.end, &before);
    assert_eq!((result.text(), result.blocks()), (&*before, &*states));
    result.edited(start, edit.range.end, new_end, &after);
    assert_eq!((result.text(), result.blocks()), (&*after, &*taken));
}

/// A conflict on different words, one on the same word, and another on different words.
fn partly_simple() -> fluxio_core::ThreeWay {
    three_way(
        "sum(a, b)\n\nlet x = 1;\n\nend(c)\n",
        "sum(a, b, more)\n\nlet x = 2;\n\nend(c, last)\n",
        "sum(a, b)?\n\nlet x = 3;\n\nend(c)?\n",
    )
}

#[test]
fn a_simple_conflict_takes_the_words_of_both_sides() {
    let three = partly_simple();
    let mut result = MergeResult::new(&three);
    let simple: Vec<_> = (0..3).map(|block| result.is_simple(block)).collect();
    assert_eq!(
        (simple, result.simple_count()),
        (vec![true, false, true], 2)
    );
    assert_eq!(result.merge_simple(1), None);
    assert_eq!(result.blocks()[1].state, BlockState::Open);
    let edit = result.merge_simple(0).unwrap();
    assert_eq!(edit.text, "sum(a, b, more)?\n");
    assert_eq!(result.blocks()[0].state, BlockState::Merged);
    let words = result.result_words(0).into_iter();
    let words: Vec<_> = words.map(|range| &result.text()[range]).collect();
    assert_eq!(words, [", more", "?"]);
}

#[test]
fn every_simple_conflict_is_merged_at_once_and_the_others_wait() {
    let three = partly_simple();
    let mut result = MergeResult::new(&three);
    let before = result.text().to_owned();
    let edit = result.merge_every_simple().unwrap();
    assert_eq!(applied(&before, &edit), result.text());
    assert_eq!(
        result.text(),
        "sum(a, b, more)?\n\nlet x = 1;\n\nend(c, last)?\n"
    );
    assert_eq!((result.simple_count(), result.open_count()), (0, 1));
    assert_eq!(result.merge_every_simple(), None);
}

#[test]
fn the_words_of_a_side_follow_the_block_to_the_result() {
    let three = partly_simple();
    let mut result = MergeResult::new(&three);
    assert_eq!(result.side_words(1, Side::Left).first(), Some(&(8..9)));
    assert!(result.result_words(1).is_empty());
    result.take(0, Side::Left, &three);
    result.take(1, Side::Right, &three);
    let word = result.result_words(1).remove(0);
    assert_eq!(&result.text()[word], "3");
}

#[test]
fn a_change_merged_by_itself_is_taken_out_and_put_back() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    let sides: Vec<_> = (0..result.changes().len())
        .map(|change| result.change_side(change))
        .collect();
    assert_eq!(sides, [Side::Left, Side::Right]);
    result.take(1, Side::Left, &three);
    let before = result.text().to_owned();
    let edit = result.toggle_change(0, &three);
    assert_eq!(applied(&before, &edit), result.text());
    assert_eq!(result.text(), "a\nb\nc\nd\ne\nF theirs\ng\nH1\n");
    assert_eq!(result.changes()[0].state, BlockState::Open);
    // The blocks after it still follow the text.
    let last = result.blocks()[1].range.clone();
    assert_eq!(&result.text()[last], "H1\n");
    result.toggle_change(0, &three);
    assert_eq!(result.text(), before);
    // A change is not a conflict: only the conflicts wait for a choice.
    assert_eq!(result.open_count(), 1);
}

#[test]
fn undo_puts_a_change_taken_out_back() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    let before = result.changes().to_vec();
    result.toggle_change(1, &three);
    let range = result.changes()[1].range.clone();
    type_in(&mut result, range, "F theirs\n");
    assert_eq!(result.changes(), before);
}

#[test]
fn a_whole_file_says_which_changes_it_leaves_out() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    result.take_file(Side::Left, &three);
    let states: Vec<_> = result.changes().iter().map(|c| c.state).collect();
    assert_eq!(states, [BlockState::Taken(Side::Left), BlockState::Open]);
    result.toggle_change(1, &three);
    assert_eq!(result.text(), "a\nB1\nc\nD mine\ne\nF theirs\ng\nH1\n");
}

#[test]
fn the_original_can_be_kept_or_wait_for_a_choice_again() {
    let three = mixed();
    let mut result = MergeResult::new(&three);
    let original = result.text().to_owned();
    // Nothing changes in the text, but the choice is made.
    result.put_original(0, true, &three);
    assert_eq!(result.text(), original);
    assert_eq!(result.blocks()[0].state, BlockState::Original);
    result.take(0, Side::Left, &three);
    result.put_original(0, false, &three);
    assert_eq!((result.text(), result.open_count()), (&*original, 2));
}

/// A conflict of three lines on the left and two on the right.
fn several() -> fluxio_core::ThreeWay {
    three_way("a\nb\nc\n", "a\nL1\nL2\nL3\nc\n", "a\nR1\nR2\nc\n")
}

#[test]
fn lines_are_taken_one_by_one_in_the_order_of_their_file() {
    let three = several();
    let mut result = MergeResult::new(&three);
    assert!(result.has_lines(0, &three));
    let edit = result.toggle_line(0, Side::Right, 1, &three).unwrap();
    // The first one takes the place of the original.
    assert_eq!((edit.range, edit.text.as_str()), (2..3, "R2"));
    assert_eq!(result.text(), "a\nR2\nc\n");
    result.toggle_line(0, Side::Left, 2, &three);
    result.toggle_line(0, Side::Left, 0, &three);
    assert_eq!(result.text(), "a\nL1\nL3\nR2\nc\n");
    assert_eq!(result.blocks()[0].state, BlockState::Lines(Side::Left));
    assert!(result.is_complete());
    // The other side first, and back.
    result.swap_lines(0, &three);
    assert_eq!(result.text(), "a\nR2\nL1\nL3\nc\n");
    result.toggle_line(0, Side::Left, 0, &three);
    assert_eq!(result.text(), "a\nR2\nL3\nc\n");
    // Only one side: there is nothing to swap.
    result.toggle_line(0, Side::Right, 1, &three);
    assert_eq!(result.swap_lines(0, &three), None);
    // Without any line, the conflict is to be chosen again.
    result.toggle_line(0, Side::Left, 2, &three);
    assert_eq!(result.text(), "a\nb\nc\n");
    assert_eq!(result.blocks()[0].state, BlockState::Open);
}

#[test]
fn every_line_of_a_side_is_that_side() {
    let three = several();
    let mut result = MergeResult::new(&three);
    result.set_lines(0, Side::Left, 0..9, true, &three);
    assert_eq!(result.blocks()[0].state, BlockState::Taken(Side::Left));
    result.set_lines(0, Side::Right, 0..2, true, &three);
    assert_eq!(result.blocks()[0].state, BlockState::Both(Side::Left));
    // From a side taken with its arrow, a line goes out.
    result.take(0, Side::Left, &three);
    result.toggle_line(0, Side::Left, 1, &three);
    assert_eq!(result.text(), "a\nL1\nL3\nc\n");
}

#[test]
fn undo_and_redo_find_the_lines_taken() {
    let three = several();
    let mut result = MergeResult::new(&three);
    result.toggle_line(0, Side::Left, 0, &three);
    result.toggle_line(0, Side::Left, 1, &three);
    result.take(0, Side::Right, &three);
    let lines = |result: &MergeResult| result.taken_lines(0, Side::Left, &three).len();
    let mut goes_to = |after: &str| {
        let (old, new) = (result.text().len(), after.len());
        result.edited(0, old, new, after);
        (lines(&result), result.blocks()[0].state)
    };
    let (some, open) = (BlockState::Lines(Side::Left), BlockState::Open);
    assert_eq!(goes_to("a\nL1\nL2\nc\n"), (2, some));
    assert_eq!(goes_to("a\nL1\nc\n"), (1, some));
    assert_eq!(goes_to("a\nb\nc\n"), (0, open));
    assert_eq!(goes_to("a\nL1\nc\n"), (1, some));
}

#[test]
fn what_was_typed_is_not_replaced_line_by_line() {
    let three = several();
    let mut result = MergeResult::new(&three);
    result.edited(2, 3, 7, "a\ntyped\nc\n");
    assert!(!result.has_lines(0, &three));
    assert_eq!(result.toggle_line(0, Side::Left, 0, &three), None);
    // A conflict of a line only has its arrows.
    let three = sample();
    assert!(!MergeResult::new(&three).has_lines(0, &three));
}

#[test]
fn a_line_without_its_ending_does_not_run_into_the_next() {
    let three = three_way("a\r\nb", "a\r\nL1\r\nL2", "a\r\nR1\r\nR2");
    let mut result = MergeResult::new(&three);
    result.toggle_line(0, Side::Left, 1, &three);
    result.toggle_line(0, Side::Right, 1, &three);
    assert_eq!(result.text(), "a\r\nL2\r\nR2");
}
