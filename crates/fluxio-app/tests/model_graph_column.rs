use fluxio_app::model::geometry::lane_x;
use fluxio_app::model::graph_column::GraphColumn;
use fluxio_app::model::skin::LAGON;

#[test]
fn the_column_first_takes_the_width_of_its_lanes() {
    let column = GraphColumn::fit(5, &LAGON, None, f32::INFINITY);
    assert_eq!((column.width, column.pile), (132.0, None));
    assert_eq!(column.lines_end(), column.width);
    let xs: Vec<f32> = (0..5).map(|lane| column.node_x(lane)).collect();
    assert_eq!(xs, [18.0, 42.0, 66.0, 90.0, 114.0]);
}

#[test]
fn many_lanes_keep_their_width_and_pile_up_past_the_first_width() {
    let column = GraphColumn::fit(30, &LAGON, None, f32::INFINITY);
    assert_eq!(column.metrics.lane_width, LAGON.lane_width);
    assert_eq!(column.width, 300.0);
    assert!(column.pile.is_some());
}

#[test]
fn few_lanes_leave_room_for_the_title() {
    assert_eq!(GraphColumn::fit(1, &LAGON, None, f32::INFINITY).width, 56.0);
    assert_eq!(GraphColumn::fit(0, &LAGON, None, f32::INFINITY).width, 56.0);
}

#[test]
fn a_narrower_column_piles_the_last_lanes_at_its_edge() {
    let column = GraphColumn::fit(8, &LAGON, Some(120.0), f32::INFINITY);
    let pile = column.pile.expect("a pile");
    assert_eq!((pile.edge, pile.center), (88.0, 104.0));
    assert_eq!(column.lines_end(), 88.0);
    // The first lanes do not move, the others are one above the other.
    assert_eq!(column.node_x(2), lane_x(2, &column.metrics));
    for lane in 4..8 {
        assert_eq!(column.node_x(lane), 104.0);
    }
}

#[test]
fn the_narrowest_column_has_every_node_in_one_line_and_no_lane() {
    let column = GraphColumn::fit(8, &LAGON, Some(0.0), f32::INFINITY);
    assert_eq!(column.width, GraphColumn::min_width(&LAGON));
    for lane in 0..8 {
        assert_eq!(column.node_x(lane), lane_x(0, &column.metrics));
    }
    assert!(column.lines_end() < column.node_x(0) - LAGON.node / 2.0);
}

#[test]
fn a_wider_column_leaves_the_lanes_where_they_are() {
    let first = GraphColumn::fit(4, &LAGON, None, f32::INFINITY);
    let wide = GraphColumn::fit(4, &LAGON, Some(400.0), f32::INFINITY);
    assert_eq!((wide.width, wide.pile), (400.0, None));
    assert_eq!(wide.node_x(3), first.node_x(3));
}

#[test]
fn everything_follows_the_zoom() {
    let column = GraphColumn::fit(8, &LAGON, Some(120.0), f32::INFINITY);
    let zoomed = column.scaled(2.0);
    assert_eq!(zoomed.width, 240.0);
    assert_eq!(zoomed.lines_end(), 2.0 * column.lines_end());
    for lane in 0..8 {
        assert_eq!(zoomed.node_x(lane), 2.0 * column.node_x(lane));
    }
}

#[test]
fn a_narrow_list_takes_room_from_the_graph() {
    for chosen in [None, Some(400.0)] {
        let column = GraphColumn::fit(8, &LAGON, chosen, 120.0);
        assert_eq!(column.width, 120.0);
        assert!(column.pile.is_some());
        let least = GraphColumn::fit(8, &LAGON, chosen, -50.0);
        assert_eq!(least.width, GraphColumn::min_width(&LAGON));
    }
}
