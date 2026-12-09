use fluxio_app::model::line_map::LineMap;

/// A block of 3 lines on the left, 1 in the middle, 2 on the right, after 10 common lines.
fn sample() -> LineMap {
    LineMap::new(vec![[0, 0, 0], [10, 10, 10], [13, 11, 12], [20, 18, 19]])
}

#[test]
fn rows_before_the_first_block_stay_the_same() {
    assert_eq!(sample().map(0, 2, 4.5), 4.5);
}

#[test]
fn a_block_maps_its_start_and_end() {
    let map = sample();
    assert_eq!(map.map(0, 1, 10.), 10.);
    assert_eq!(map.map(0, 1, 13.), 11.);
    assert_eq!(map.map(1, 2, 11.), 12.);
}

#[test]
fn rows_inside_a_block_are_spread_linearly() {
    assert_eq!(sample().map(0, 2, 11.5), 11.);
}

#[test]
fn rows_after_the_last_block_keep_its_offset() {
    let map = sample();
    assert_eq!(map.map(0, 1, 16.), 14.);
    assert_eq!(map.map(0, 1, 25.), 23.);
    assert_eq!(map.map(1, 0, 23.), 25.);
}

#[test]
fn an_empty_side_jumps_over_the_block() {
    // Both added lines: nothing on the left, 4 lines on the right.
    let map = LineMap::new(vec![[0, 0, 0], [5, 5, 5], [5, 5, 9], [8, 8, 12]]);
    assert_eq!(map.map(0, 2, 5.), 9.);
    assert_eq!(map.map(2, 0, 7.), 5.);
}

#[test]
fn no_anchor_maps_a_row_to_itself() {
    assert_eq!(LineMap::default().map(0, 1, 7.), 7.);
}
