use fluxio_app::model::panel_widths::{MIN_ROOM, PanelWidths};

#[test]
fn a_wide_window_leaves_every_panel_its_width() {
    let widths = PanelWidths::fit(1500.0, Some(240.0), 1.0);
    assert!(widths.refs.contains(&240.0));
    assert!(widths.detail.contains(&340.0));
}

#[test]
fn the_right_panel_stops_where_the_graph_needs_its_room() {
    let widths = PanelWidths::fit(1000.0, Some(240.0), 1.0);
    assert_eq!(widths.detail.end, 1000.0 - 240.0 - widths.min_center);
    let alone = PanelWidths::fit(1000.0, None, 1.0);
    assert_eq!(alone.detail.end, 1000.0 - alone.min_center);
}

#[test]
fn everything_fits_in_the_smallest_window() {
    for zoom in [0.5, 1.0, 2.0] {
        let room = MIN_ROOM * zoom;
        let widths = PanelWidths::fit(room, Some(600.0), zoom);
        assert_eq!(widths.refs.end, widths.refs.start);
        assert_eq!(widths.detail.end, widths.detail.start);
        assert_eq!(
            widths.refs.end + widths.min_center + widths.detail.end,
            room
        );
    }
}

#[test]
fn the_graph_gives_way_before_the_panels() {
    let usual = PanelWidths::fit(1500.0, Some(240.0), 1.0);
    for room in [700.0, 500.0, 100.0] {
        let widths = PanelWidths::fit(room, Some(240.0), 1.0);
        assert!(widths.min_center < usual.min_center);
        assert_eq!(widths.refs.start, usual.refs.start);
        assert_eq!(widths.detail.start, usual.detail.start);
    }
}
